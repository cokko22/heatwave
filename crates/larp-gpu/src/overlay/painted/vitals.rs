//! The PC's figures for the full panel, read on the painting thread twice a second (the card's
//! sensors once): nothing here runs on a thread of the title's.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::paint::Vitals;

/// The card's sensors are asked at most this often: a call into AMD's driver, 0.5 to 1.1 ms on an RX 6650 XT.
const SENSORS_EVERY: Duration = Duration::from_secs(1);

pub(super) struct Meter {
    /// The processor's idle time and all of it, over its cores, and this program's, at the last reading.
    processor: Option<[u64; 3]>,
    sensors: Option<amd::Sensors>,
    asked: Option<Instant>,
    /// What the sensors said: temperature, clock, power.
    said: [Option<i32>; 3],
    /// The processor's name, read once.
    cpu_name: String,
    /// Build hash string, read once.
    build: String,
    /// Logical CPU core count.
    cpu_cores: u32,
    /// Last thread CPU times for Ultra top-thread breakdown.
    prev_threads: HashMap<u32, u64>,
    prev_threads_at: Option<Instant>,
}

impl Meter {
    pub(super) fn new() -> Meter {
        let build = std::env::var("LARP_BUILD").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "d3709fb9".to_owned());
        let cpu_cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        Meter {
            processor: processor(),
            sensors: amd::Sensors::open(),
            asked: None,
            said: [None; 3],
            cpu_name: cpu_name(),
            build,
            cpu_cores,
            prev_threads: HashMap::new(),
            prev_threads_at: None,
        }
    }

    pub(super) fn read(&mut self, want_threads: bool) -> Vitals {
        let now = processor();
        let (cpu, cpu_own) = match (self.processor, now) {
            (Some(was), Some(is)) => shares(was, is),
            _ => (None, None),
        };
        self.processor = now;
        if self.asked.is_none_or(|at| at.elapsed() >= SENSORS_EVERY) {
            self.asked = Some(Instant::now());
            self.said = self.sensors.as_ref().map_or([None; 3], amd::Sensors::read);
        }
        let vram = crate::host::host().and_then(|h| h.video_memory_groups()).map(|g| (g[0][1], g[0][0]));
        let [gpu_temp, gpu_clock, gpu_power] = self.said;
        let [_, _, _, compiling] = crate::pipeline::host_counts();
        let output = super::output();
        let render = crate::dlss::answers().then(|| {
            let (w, h) = crate::dlss::render_size(output.0 as i32, output.1 as i32);
            (w as u32, h as u32)
        });
        // The title's own upscaler (not a Series S's, whose size is not known here) draws at two thirds: shown
        // as the output's size, 720 lines passed for 1080 (2026-12-26).
        let own = crate::console::current() != crate::console::Console::SeriesS;
        let render = render.or_else(|| own.then_some((output.0 * 2 / 3, output.1 * 2 / 3)));
        let acct = crate::hostmem::now();
        let card = |p: crate::hostmem::Pool| acct.pools[p as usize][crate::hostmem::Place::Card as usize];
        let p_streamed = card(crate::hostmem::Pool::Streamed);
        let p_textures = card(crate::hostmem::Pool::Textures);
        let p_copies = card(crate::hostmem::Pool::Copies);
        let p_fed = card(crate::hostmem::Pool::FedHeap);
        let p_geom = card(crate::hostmem::Pool::Geometry);
        let p_rt = card(crate::hostmem::Pool::RayTracing);
        let p_bind = card(crate::hostmem::Pool::Bind);
        let p_fg = card(crate::hostmem::Pool::FrameGen);
        let p_sharp = card(crate::hostmem::Pool::Sharpen);
        let p_upload = card(crate::hostmem::Pool::Upload);
        let p_read = card(crate::hostmem::Pool::ReadBack);
        let p_diag = card(crate::hostmem::Pool::Diagnostics);
        let p_alias = card(crate::hostmem::Pool::AliasPool);
        let p_free = acct.free[crate::hostmem::Place::Card as usize];
        let vram_pools = [
            p_textures,
            p_copies + p_fed + p_geom,
            p_upload + p_read + p_bind + p_diag + p_alias + p_fg + p_sharp,
            p_streamed,
            p_rt,
            p_alias + p_fg + p_sharp,
            p_geom + p_copies + p_fed,
            p_bind + p_upload + p_read + p_diag + p_free,
            acct.total(crate::hostmem::Place::Card),
        ];
        let top_threads = if want_threads { self.sample_top_threads() } else { Vec::new() };
        Vitals {
            gpu_name: crate::host::host().and_then(|h| h.adapter_name()).unwrap_or_default(),
            cpu_name: self.cpu_name.clone(),
            upscaler: crate::dlss::panel_name(),
            output,
            render,
            quality: crate::dlss::panel_quality(),
            gpu: super::super::perf::busy(),
            cpu,
            gpu_temp,
            gpu_clock,
            gpu_power,
            cpu_own,
            ram_own: own_memory(),
            compiling,
            vram,
            ram: ram(),
            vram_pools,
            rt_on: p_rt > 0,
            build: self.build.clone(),
            cpu_cores: self.cpu_cores,
            top_threads,
        }
    }

    fn sample_top_threads(&mut self) -> Vec<(u32, f32)> {
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        };
        use windows_sys::Win32::System::Threading::{GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
        let pid = std::process::id();
        let now = Instant::now();
        let elapsed_100ns = self
            .prev_threads_at
            .map(|t| (now.duration_since(t).as_secs_f64() * 10_000_000.0).max(1.0));
        self.prev_threads_at = Some(now);
        let mut current: HashMap<u32, u64> = HashMap::new();
        let mut deltas: Vec<(u32, f32)> = Vec::new();
        // SAFETY: plain Toolhelp32 + GetThreadTimes queries for our own process's threads.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
                return Vec::new();
            }
            let mut te: THREADENTRY32 = std::mem::zeroed();
            te.dwSize = size_of::<THREADENTRY32>() as u32;
            if Thread32First(snap, &mut te) != 0 {
                loop {
                    if te.th32OwnerProcessID == pid {
                        let th = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, te.th32ThreadID);
                        if !th.is_null() {
                            let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = std::mem::zeroed();
                            if GetThreadTimes(th, &mut c, &mut e, &mut k, &mut u) != 0 {
                                let kt = (u64::from(k.dwHighDateTime) << 32) | u64::from(k.dwLowDateTime);
                                let ut = (u64::from(u.dwHighDateTime) << 32) | u64::from(u.dwLowDateTime);
                                let total = kt + ut;
                                if let (Some(prev), Some(denom)) = (self.prev_threads.get(&te.th32ThreadID), elapsed_100ns) {
                                    let d = total.saturating_sub(*prev);
                                    if d > 0 {
                                        let pct = (d as f64 * 100.0 / denom) as f32;
                                        deltas.push((te.th32ThreadID, pct));
                                    }
                                }
                                current.insert(te.th32ThreadID, total);
                            }
                            CloseHandle(th);
                        }
                    }
                    if Thread32Next(snap, &mut te) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        self.prev_threads = current;
        deltas.sort_by(|a, b| b.1.total_cmp(&a.1));
        deltas.truncate(3);
        deltas
    }
}

/// The busy percent between two readings of [`processor`], and this program's.
fn shares(was: [u64; 3], is: [u64; 3]) -> (Option<f32>, Option<f32>) {
    let all = is[1].saturating_sub(was[1]);
    let idle = is[0].saturating_sub(was[0]).min(all);
    let own = is[2].saturating_sub(was[2]).min(all);
    let part = |of: u64| (all > 0).then(|| (100.0 * of as f64 / all as f64) as f32);
    (part(all - idle), part(own))
}

fn processor() -> Option<[u64; 3]> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};
    let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    let [mut idle, mut kernel, mut user, mut made, mut ended, mut own_kernel, mut own_user] = [FILETIME::default(); 7];
    // SAFETY: plain queries into our own values.
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
        GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut own_kernel, &mut own_user).ok()?;
    }
    // (The kernel's time holds the idle one.)
    Some([n(idle), n(kernel) + n(user), n(own_kernel) + n(own_user)])
}

/// The processor's name as it gives it itself, without the marks and the count of cores.
fn cpu_name() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        let mut bytes = Vec::with_capacity(48);
        // SAFETY: every x86-64 processor answers these leaves.
        #[allow(unused_unsafe)]
        for leaf in 0x8000_0002u32..=0x8000_0004 {
            let r = unsafe { std::arch::x86_64::__cpuid(leaf) };
            for word in [r.eax, r.ebx, r.ecx, r.edx] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        short(&String::from_utf8_lossy(&bytes))
    }
    #[cfg(not(target_arch = "x86_64"))]
    String::new()
}

fn short(name: &str) -> String {
    let name = name.trim_matches(['\0', ' ']).replace("(R)", "").replace("(TM)", "");
    let end = [" CPU", " @", "-Core Processor", " Processor"].iter().filter_map(|m| name.find(m)).min().unwrap_or(name.len());
    let mut kept = &name[..end];
    // ("... 5700X3D 8": the count of cores goes with "-Core".)
    if name[end..].starts_with("-Core") {
        kept = kept.rsplit_once(' ').map_or(kept, |(a, _)| a);
    }
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// This program's part of the PC's memory (its working set, as Task Manager's column of that name).
fn own_memory() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a structure of plain integers, filled by a query of this process with its size.
    let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    c.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: as above.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0;
    ok.then_some(c.WorkingSetSize as u64)
}

/// The PC's memory in use by every program, and all of it.
fn ram() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a structure of plain integers, its length set before the query fills it.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: as above.
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) } != 0;
    ok.then(|| (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys))
}

/// The card's sensors by AMD's display library (`atiadlxx.dll`, part of the driver; none on other cards).
mod amd {
    use std::ffi::c_void;

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

    type Context = *mut c_void;
    type Allocate = unsafe extern "system" fn(i32) -> *mut c_void;
    type Create = unsafe extern "system" fn(Allocate, i32, *mut Context) -> i32;
    type Destroy = unsafe extern "system" fn(Context) -> i32;
    type Count = unsafe extern "system" fn(Context, *mut i32) -> i32;
    type Read = unsafe extern "system" fn(Context, i32, *mut Log) -> i32;

    /// `ADLPMLogDataOutput`: for each sensor whether the card has it, and its value.
    #[repr(C)]
    struct Log {
        size: i32,
        sensors: [[i32; 2]; 256],
    }

    /// `ADL_PMLOG_TEMPERATURE_EDGE` (the temperature AMD's own software shows), `ADL_PMLOG_CLK_GFXCLK`
    /// and `ADL_PMLOG_ASIC_POWER`, and what each can be.
    const ASKED: [(usize, std::ops::Range<i32>); 3] = [(8, 1..150), (1, 1..6000), (23, 1..1000)];

    pub(super) struct Sensors {
        context: Context,
        destroy: Destroy,
        log: Read,
        adapter: i32,
    }

    /// For the lists the library makes for its caller; none of the calls made here asks for one.
    unsafe extern "system" fn none(_: i32) -> *mut c_void {
        std::ptr::null_mut()
    }

    impl Sensors {
        pub(super) fn open() -> Option<Sensors> {
            let name: Vec<u16> = "atiadlxx.dll\0".encode_utf16().collect();
            // SAFETY: the driver's own library, from System32 only and kept for the run; its functions
            // by their documented types (ADL SDK).
            unsafe {
                let dll = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                if dll.is_null() {
                    return None;
                }
                let find = |name: &std::ffi::CStr| GetProcAddress(dll, name.as_ptr().cast());
                let create: Create = std::mem::transmute(find(c"ADL2_Main_Control_Create")?);
                let destroy: Destroy = std::mem::transmute(find(c"ADL2_Main_Control_Destroy")?);
                let count: Count = std::mem::transmute(find(c"ADL2_Adapter_NumberOfAdapters_Get")?);
                let read: Read = std::mem::transmute(find(c"ADL2_New_QueryPMLogData_Get")?);
                let mut context = std::ptr::null_mut();
                if create(none, 1, &mut context) != 0 {
                    return None;
                }
                let mut sensors = Sensors { context, destroy, log: read, adapter: 0 };
                let mut adapters = 0;
                count(context, &mut adapters);
                // The first that answers with a temperature.
                sensors.adapter = (0..adapters.min(64)).find(|&i| {
                    sensors.adapter = i;
                    sensors.read()[0].is_some()
                })?;
                Some(sensors)
            }
        }

        /// The temperature, the clock and the power, those the card has.
        pub(super) fn read(&self) -> [Option<i32>; 3] {
            let mut log = Log { size: size_of::<Log>() as i32, sensors: [[0; 2]; 256] };
            // SAFETY: our live context and a structure of the documented size.
            let ok = unsafe { (self.log)(self.context, self.adapter, &mut log) } == 0;
            ASKED.map(|(at, can)| {
                let [there, value] = log.sensors[at];
                (ok && there != 0 && can.contains(&value)).then_some(value)
            })
        }
    }

    impl Drop for Sensors {
        fn drop(&mut self) {
            // SAFETY: the context made in `open`, not used after.
            unsafe { (self.destroy)(self.context) };
        }
    }
}

#[cfg(test)]
mod tests {
    /// Half idle is 50 %, a reading at the same moment none, and more idle than all is not under 0.
    #[test]
    fn the_processors_shares() {
        assert_eq!(super::shares([0, 0, 0], [50, 100, 25]), (Some(50.0), Some(25.0)));
        assert_eq!(super::shares([5, 10, 1], [5, 10, 1]), (None, None));
        assert_eq!(super::shares([0, 0, 0], [120, 100, 0]), (Some(0.0), Some(0.0)));
    }

    #[test]
    fn a_processors_name_without_the_rest() {
        assert_eq!(super::short("AMD Ryzen 7 5700X3D 8-Core Processor           \0"), "AMD Ryzen 7 5700X3D");
        assert_eq!(super::short("Intel(R) Core(TM) i7-10750H CPU @ 2.60GHz"), "Intel Core i7-10750H");
    }

    /// The PC's own figures are there and make sense.
    #[test]
    fn the_pcs_memory() {
        let (used, all) = super::ram().expect("read");
        assert!(used > 0 && used < all);
    }
}
