//! Every frame that goes to the screen, whoever made it: what the performance panel shows after the
//! title's own rate when a program between us and Windows adds frames (OptiScaler, DLSS Enabler).
//!
//! Such a program stands in for `dxgi.dll` beside ours: we present to its swap chain, and it presents to
//! Windows', once for our frame and once for each it made. So the count is taken there: the `Present` and
//! `Present1` entries of the function table that Windows' swap chains share lead through ours, which count
//! and go on. Only with such a program loaded, and only once the panel is on; nothing else is changed.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_CREATE_FACTORY_FLAGS, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::{GUID, HRESULT, Interface};

/// Presents Windows was given since the entries lead through ours.
static COUNT: AtomicU64 = AtomicU64::new(0);
/// Windows' own `Present` and `Present1`.
static REAL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// Places in `IDXGISwapChain1`'s function table.
const PRESENT: usize = 8;
const PRESENT1: usize = 22;

/// A present that only asks (`DXGI_PRESENT_TEST`) shows nothing.
const TEST: u32 = 1;

type Present = unsafe extern "system" fn(usize, u32, u32) -> HRESULT;
type Present1 = unsafe extern "system" fn(usize, u32, u32, usize) -> HRESULT;

unsafe extern "system" fn present(chain: usize, interval: u32, flags: u32) -> HRESULT {
    if flags & TEST == 0 {
        COUNT.fetch_add(1, Relaxed);
    }
    // SAFETY: the entry this one took the place of, stored before it did.
    let real: Present = unsafe { std::mem::transmute(REAL[0].load(Relaxed)) };
    // SAFETY: the caller's own arguments.
    unsafe { real(chain, interval, flags) }
}

unsafe extern "system" fn present1(chain: usize, interval: u32, flags: u32, parameters: usize) -> HRESULT {
    if flags & TEST == 0 {
        COUNT.fetch_add(1, Relaxed);
    }
    // SAFETY: as in [`present`].
    let real: Present1 = unsafe { std::mem::transmute(REAL[1].load(Relaxed)) };
    // SAFETY: as in [`present`].
    unsafe { real(chain, interval, flags, parameters) }
}

/// The presents Windows was given so far; none while no program stands between (or the entries could not be
/// taken: said once). `queue`: one of the host's, for the swap chain whose table shows where the entries are.
pub(crate) fn count(queue: impl FnOnce() -> Option<ID3D12CommandQueue>) -> Option<u64> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        let Some((_, by)) = crate::dlss::proxy_core() else { return false };
        match queue().ok_or_else(|| "no host queue".to_owned()).and_then(|q| take(&q)) {
            Ok(()) => {
                tracing::info!("performance panel: frames made by {by} are counted where Windows is given them");
                true
            }
            Err(why) => {
                tracing::warn!("performance panel: frames made by {by} are not counted: {why}");
                false
            }
        }
    });
    on.then(|| COUNT.load(Relaxed))
}

/// The loaded module that is Windows' own `dxgi.dll`, and where it lies. Out of the list of what is loaded:
/// asked for by its whole path, OptiScaler answers with itself (2026-12-26).
fn windows_own() -> Result<(windows_sys::Win32::Foundation::HMODULE, std::ops::Range<usize>), String> {
    use windows_sys::Win32::System::ProcessStatus::{
        GetModuleInformation, K32EnumProcessModules, K32GetModuleFileNameExW, MODULEINFO,
    };
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut folder = [0u16; 260];
    // SAFETY: our buffer and its length.
    let n = unsafe { GetSystemDirectoryW(folder.as_mut_ptr(), folder.len() as u32) } as usize;
    let own = format!("{}\\dxgi.dll", String::from_utf16_lossy(folder.get(..n).unwrap_or_default())).to_lowercase();
    // SAFETY: this process.
    let process = unsafe { GetCurrentProcess() };
    let mut modules = vec![std::ptr::null_mut(); 2048];
    let mut bytes = 0;
    // SAFETY: our buffer and its size.
    if unsafe { K32EnumProcessModules(process, modules.as_mut_ptr(), size_of_val(&modules[..]) as u32, &raw mut bytes) } == 0 {
        return Err("the loaded modules are not told".into());
    }
    modules.truncate(bytes as usize / size_of::<usize>());
    for module in modules {
        let mut path = [0u16; 520];
        // SAFETY: a loaded module, our buffer and its length.
        let n = unsafe { K32GetModuleFileNameExW(process, module, path.as_mut_ptr(), path.len() as u32) } as usize;
        if String::from_utf16_lossy(&path[..n.min(path.len())]).to_lowercase() != own {
            continue;
        }
        let mut of = MODULEINFO { lpBaseOfDll: std::ptr::null_mut(), SizeOfImage: 0, EntryPoint: std::ptr::null_mut() };
        // SAFETY: a loaded module and a place of the size given.
        if unsafe { GetModuleInformation(process, module, &raw mut of, size_of::<MODULEINFO>() as u32) } == 0 {
            return Err("Windows' dxgi.dll does not tell its size".into());
        }
        let start = of.lpBaseOfDll as usize;
        return Ok((module, start..start + of.SizeOfImage as usize));
    }
    Err("Windows' dxgi.dll is not loaded".into())
}

/// Whether the eight bytes at `at` can be read.
fn readable(at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
    if at < 0x1_0000 || at % 8 != 0 {
        return false;
    }
    // SAFETY: plain data, for which zeros are a value.
    let mut of: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a place of the size given; any address may be asked about.
    let told = unsafe { VirtualQuery(at as _, &raw mut of, size_of::<MEMORY_BASIC_INFORMATION>()) };
    told != 0 && of.State == MEM_COMMIT && of.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && of.Protect != 0
}

/// The function table of the swap chain of Windows' own that `chain` is, or that it is wrapped around: a
/// wrapper keeps the pointer to it among its first fields.
fn table_of(chain: &IDXGISwapChain1, own: &std::ops::Range<usize>) -> Option<*mut usize> {
    let object = chain.as_raw() as usize;
    // SAFETY: (all three) read only where [`readable`] says so.
    let word = |at: usize| readable(at).then(|| unsafe { (at as *const usize).read() });
    let table = word(object)?;
    if own.contains(&table) {
        return Some(table as *mut usize);
    }
    (1..32).filter_map(|i| word(object + i * 8)).find_map(|inner| {
        let table = word(inner).filter(|t| own.contains(t))?;
        // (An object of Windows' dxgi.dll; it says itself whether it is a swap chain.)
        // SAFETY: its first word is a function table of that library, whose objects are all COM objects; not
        // released here.
        let inner = std::mem::ManuallyDrop::new(unsafe { windows::core::IUnknown::from_raw(inner as _) });
        let same = inner.cast::<IDXGISwapChain1>().ok()?;
        // SAFETY: a live object.
        let its = unsafe { *same.as_raw().cast::<usize>() };
        own.contains(&its).then_some(if its == table { table } else { its } as *mut usize)
    })
}

/// Leads both entries through ours.
fn take(queue: &ID3D12CommandQueue) -> Result<(), String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let (library, own) = windows_own()?;
    // SAFETY: a loaded module and a terminated name.
    let make = unsafe { GetProcAddress(library, c"CreateDXGIFactory2".as_ptr().cast()) }.ok_or("no CreateDXGIFactory2")?;
    type Make = unsafe extern "system" fn(DXGI_CREATE_FACTORY_FLAGS, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT;
    // SAFETY: that function's own form.
    let make: Make = unsafe { std::mem::transmute(make) };
    let mut factory: Option<IDXGIFactory2> = None;
    // SAFETY: the interface asked for is the one the place holds.
    unsafe { make(DXGI_CREATE_FACTORY_FLAGS(0), &IDXGIFactory2::IID, (&raw mut factory).cast()) }.ok().map_err(|e| e.to_string())?;
    let factory = factory.ok_or("no factory")?;
    // A swap chain no window shows, for its table alone.
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: 8,
        Height: 8,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        ..Default::default()
    };
    // SAFETY: a live queue and a whole description.
    let chain: IDXGISwapChain1 =
        unsafe { factory.CreateSwapChainForComposition(queue, &desc, None) }.map_err(|e| format!("no swap chain to look at: {e}"))?;
    let table = table_of(&chain, &own).ok_or("the swap chain is not Windows' own, nor wrapped around one")?;
    for (at, ours, real) in [(PRESENT, present as Present as usize, &REAL[0]), (PRESENT1, present1 as Present1 as usize, &REAL[1])] {
        // SAFETY: inside the table.
        let entry = unsafe { table.add(at) };
        // SAFETY: as above.
        real.store(unsafe { entry.read_volatile() }, Relaxed);
        let mut was = 0;
        // SAFETY: the eight bytes of the entry, made writable for the one store (a whole aligned word:
        // a thread that presents reads the old or the new) and as they were after it.
        unsafe {
            if VirtualProtect(entry.cast(), 8, PAGE_READWRITE, &raw mut was) == 0 {
                return Err("the entries cannot be changed".into());
            }
            (*entry.cast::<AtomicUsize>()).store(ours, std::sync::atomic::Ordering::SeqCst);
            VirtualProtect(entry.cast(), 8, was, &raw mut was);
        }
    }
    Ok(())
}

/// The frames shown for each of the title's (0: none are made), of the rates over the same while.
pub(crate) fn times(title: f64, screen: f64) -> u32 {
    // (A frame more or less at the ends of a short while is not generation.)
    if title < 1.0 || screen < title * 1.4 { 0 } else { (screen / title).round().max(2.0) as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12CreateDevice, ID3D12Device,
    };

    #[test]
    fn generated_frames_are_told_from_a_frame_at_the_edge() {
        assert_eq!(times(37.0, 37.9), 0);
        assert_eq!(times(37.0, 74.1), 2);
        assert_eq!(times(37.0, 110.0), 3);
        assert_eq!(times(30.0, 121.0), 4);
        assert_eq!(times(0.0, 60.0), 0);
    }

    /// A window's swap chain, made after the entries were taken, is counted at each present by either
    /// call and still presents; one that only asks is not counted.
    #[test]
    #[ignore = "needs a card and a desktop"]
    fn presents_of_a_window_are_counted_on_the_card() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_PRESENT, DXGI_PRESENT_PARAMETERS, DXGI_PRESENT_TEST};
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPED};
        use windows::core::w;
        // SAFETY: plain creation, each checked; the window is this thread's.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
            let device = device.unwrap();
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            take(&queue).unwrap();
            let window =
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("count"), WS_OVERLAPPED, 0, 0, 64, 64, None, None, None, None)
                    .unwrap();
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: 64,
                Height: 64,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 3,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                ..Default::default()
            };
            let chain = factory.CreateSwapChainForHwnd(&queue, window, &desc, None, None).unwrap();
            let before = COUNT.load(Relaxed);
            for _ in 0..5 {
                chain.Present(0, DXGI_PRESENT(0)).ok().unwrap();
            }
            assert_eq!(COUNT.load(Relaxed) - before, 5);
            for _ in 0..3 {
                chain.Present1(0, DXGI_PRESENT(0), &DXGI_PRESENT_PARAMETERS::default()).ok().unwrap();
            }
            assert_eq!(COUNT.load(Relaxed) - before, 8);
            let _ = chain.Present(0, DXGI_PRESENT_TEST);
            assert_eq!(COUNT.load(Relaxed) - before, 8);
            assert_eq!(chain.GetLastPresentCount().unwrap(), 8);
            drop(chain);
            DestroyWindow(window).unwrap();
        }
    }
}
