//! Heatwave native GTA 6 Pause Menu plugin (`heatwave-menu.asi`).
//! Registers a top-level `"Heatwave"` row right inside GTA 6's Pause Menu
//! (under `Settings`, above `Exit Game` / `Just Quit`).
//! Clicking it opens a dedicated native `"HEATWAVE"` Settings Page via VISE's
//! `settings_page_create` / `settings_page_open` (palm-tree backdrop, Q/E tabs,
//! native toggles & selectors, right-hand description panel, BACK / RESTORE ALL).

use std::ffi::{CString, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, VK_F10, keybd_event};

// ---- VISE C ABI (verified against sdk/include/vise.h & core/include/vise/game_ui.hpp) ----

const VISE_OK: i32 = 0;
const VISE_LOG_INFO: i32 = 2;
const VISE_PAUSE_ENTRY_FLAG_TOP_LEVEL: u32 = 1;
const VISE_PAUSE_ICON_DEFAULT: u32 = 0;
const VISE_PAUSE_ICON_STOCK: u32 = 2;

const VISE_SETTINGS_ROW_BOOL: u32 = 0;
const VISE_SETTINGS_ROW_LIST: u32 = 3;
const VISE_SETTINGS_ROW_ACTION: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ViseStrView {
    data: *const u8,
    len: usize,
}

impl ViseStrView {
    const fn from_str(s: &'static str) -> Self {
        Self { data: s.as_ptr(), len: s.len() }
    }
    fn from_slice(s: &str) -> Self {
        Self { data: s.as_ptr(), len: s.len() }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ViseHandle {
    value: u64,
}

#[repr(C)]
pub struct VisePluginInfoV1 {
    size: u32,
    abi_major: u16,
    abi_minor: u16,
    name: ViseStrView,
    version: ViseStrView,
    author: ViseStrView,
}

type ViseTickFn = extern "system" fn(user: *mut c_void, dt: f64);
type VisePauseSelectFn = extern "system" fn(user: *mut c_void, entry: ViseHandle) -> i32;
type VisePauseCommandFn = extern "system" fn(user: *mut c_void, entry: ViseHandle, cmd: u32) -> i32;

#[repr(C)]
struct VisePauseEntryDescV1 {
    size: u32,
    flags: u32,
    label: ViseStrView,
    on_select: Option<VisePauseSelectFn>,
    on_command: Option<VisePauseCommandFn>,
    user: *mut c_void,
    icon_kind: u32,
    icon_index: u32,
    icon_key: u64,
}

// Host API offsets (exact from vise.h):
const HOST_OFF_CTX: usize = 0x08;
const HOST_OFF_LOG: usize = 0x10;
const HOST_OFF_REG_TICK: usize = 0x18;
const HOST_OFF_UNREG_TICK: usize = 0x20;
const HOST_OFF_REG_PAUSE: usize = 0xB8;
const HOST_OFF_UNREG_PAUSE: usize = 0xC0;

// GameUI API offsets (exact from game_ui.hpp):
const GUI_OFF_SIZE: usize = 0x00;
const GUI_OFF_AVAIL: usize = 0x08;
const GUI_OFF_CTX: usize = 0x10;
const GUI_OFF_PICTURE_RGBA: usize = 0x250;
const GUI_OFF_PAUSE_CLOSE: usize = 0x300;
const GUI_OFF_PAGE_CREATE: usize = 0x318;
const GUI_OFF_PAGE_DESTROY: usize = 0x320;
const GUI_OFF_TAB_ADD: usize = 0x328;
const GUI_OFF_SECTION_ADD: usize = 0x330;
const GUI_OFF_ROW_ADD: usize = 0x338;
const GUI_OFF_ROW_POLL: usize = 0x358;
const GUI_OFF_PAGE_OPEN: usize = 0x360;
const GUI_OFF_ROW_SET_HELP: usize = 0x370;

#[repr(C)]
struct ViseSettingsRowDescV1 {
    size: u32,
    kind: u32,
    label: *const u8,
    help: *const u8,
    int_value: i32,
    int_min: i32,
    int_max: i32,
    int_step: i32,
    int_default: i32,
    float_value: f32,
    float_min: f32,
    float_max: f32,
    float_step: f32,
    float_default: f32,
    options: *const *const u8,
    option_count: u32,
    flags: u32,
}

type LogFn = extern "system" fn(*mut c_void, i32, ViseStrView);
type RegTickFn = extern "system" fn(*mut c_void, ViseTickFn, *mut c_void, *mut ViseHandle) -> i32;
type UnregTickFn = extern "system" fn(*mut c_void, ViseHandle) -> i32;
type RegPauseFn = extern "system" fn(*mut c_void, *const VisePauseEntryDescV1, *mut ViseHandle) -> i32;
type UnregPauseFn = extern "system" fn(*mut c_void, ViseHandle) -> i32;

type GetGameUiApiFn = extern "system" fn(*mut u8, u32) -> i32;
type PictureRgbaFn = extern "system" fn(*mut c_void, *const u8, u32, u32, *const u8, usize, *mut u64) -> i32;
type PageCreateFn = extern "system" fn(*mut c_void, *const u8, *mut u32) -> i32;
type PageDestroyFn = extern "system" fn(*mut c_void, u32) -> i32;
type TabAddFn = extern "system" fn(*mut c_void, u32, *const u8, *mut u32) -> i32;
type SecAddFn = extern "system" fn(*mut c_void, u32, *const u8, *mut u32) -> i32;
type RowAddFn = extern "system" fn(*mut c_void, u32, *const ViseSettingsRowDescV1, *mut u32) -> i32;
type RowPollFn = extern "system" fn(*mut c_void, u32, *mut i32, *mut f32, *mut i32) -> i32;
type PageOpenFn = extern "system" fn(*mut c_void, u32) -> i32;
type RowSetHelpFn = extern "system" fn(*mut c_void, u32, *const u8) -> i32;
type PauseCloseFn = extern "system" fn(*mut c_void) -> i32;

static HOST_PTR: AtomicUsize = AtomicUsize::new(0);
static GUI_PTR: AtomicUsize = AtomicUsize::new(0);
static TICK_HANDLE: Mutex<ViseHandle> = Mutex::new(ViseHandle { value: 0 });
static PAUSE_HANDLE: Mutex<ViseHandle> = Mutex::new(ViseHandle { value: 0 });
static PAGE_ID: AtomicU32 = AtomicU32::new(0);
static BUILT: AtomicBool = AtomicBool::new(false);
static OPEN_REQUESTED: AtomicBool = AtomicBool::new(false);
static POLLER_STARTED: AtomicBool = AtomicBool::new(false);
static POLLER_STOP: AtomicBool = AtomicBool::new(false);
const HEATWAVE_STOCK_ICON_ARG: u32 = 5;

const ICON_NORM_RGBA: &[u8] = include_bytes!("../assets/pause_icon_norm.rgba");
const ICON_FOCUS_RGBA: &[u8] = include_bytes!("../assets/pause_icon_focus.rgba");

// Exact TxdStore hash table RVAs recovered from game_scarlett_master.exe @ 0x19E9AB7..0x19E9AE0
const TXD_MAP_COUNT_RVA: usize = 0x0AB4_2F20;
const TXD_MAP_BUCKETS_RVA: usize = 0x0AB4_2F18;
const TXD_MAP_ENTRIES_RVA: usize = 0x0AB4_2F08;
const STOCK_PAUSE_TXD: u64 = 0xF12C_8D5E_71C5_119B;

unsafe fn txd_map_find(game_base: usize, key: u64) -> Option<u32> {
    let count = ptr::read_unaligned((game_base + TXD_MAP_COUNT_RVA) as *const u32);
    let buckets = ptr::read_unaligned((game_base + TXD_MAP_BUCKETS_RVA) as *const *const i32);
    let entries = ptr::read_unaligned((game_base + TXD_MAP_ENTRIES_RVA) as *const *const u8);
    if count == 0 || buckets.is_null() || entries.is_null() {
        return None;
    }
    let b = (key % count as u64) as usize;
    let mut idx = ptr::read_unaligned(buckets.add(b));
    let mut guard = 0;
    while idx >= 0 && guard < 64 {
        let e = entries.add((idx as usize) * 16);
        let ek = ptr::read_unaligned(e as *const u64);
        if ek == key {
            let slot = ptr::read_unaligned(e.add(8) as *const u32);
            return Some(slot);
        }
        idx = ptr::read_unaligned(e.add(12) as *const i32);
        guard += 1;
    }
    None
}

static ICON_NORM_KEY: AtomicU64 = AtomicU64::new(0);
static ICON_FOCUS_KEY: AtomicU64 = AtomicU64::new(0);
static PROBE_DONE: AtomicBool = AtomicBool::new(false);
static PROBE_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static PROBE_ORIG_CONT: AtomicUsize = AtomicUsize::new(0);

const PAUSE_LABEL_PATCH_RVA: usize = 0x152939;
const PAUSE_LABEL_PROLOGUE: [u8; 16] = [
    0x4C, 0x89, 0x4C, 0x24, 0x20,
    0x55,
    0x41, 0x54,
    0x41, 0x55,
    0x41, 0x56,
    0x48, 0x83, 0xEC, 0x48,
];

// fwTxdStore::GetTxd(store, slot) -> fwTxd* is at RVA 0x0003B530? No, read pool directly:
// From 0x19E9B10: pool = game_base + 0x0AB4_2E90 (base slot table @ +0x00 or +0x08).
const TXD_STORE_RVA: usize = 0x0AB4_2E88;
const GET_TXD_FN_RVA: usize = 0x0003_B530;

const STOCK_ICON_VTABLE_OFF: usize = 0x0619_DBA0;
const STOCK_ICON_PAIRS: [(u32, u32); 7] = [
    (0xEEEF_2841, 0xB832_F9A3),
    (0x5485_3F96, 0xFB72_01DB),
    (0x49F4_50F8, 0x93D0_2962),
    (0xFC40_FF6E, 0x803C_5B31),
    (0xBC3F_3895, 0xC07F_5D37),
    (0x2216_0851, 0x4FAF_39EF),
    (0x0BC8_0642, 0xBD1D_2485),
];

const NORM_CODE: u32 = 0x24C3_D363; // joaat("heatwave_pause_norm")
const FOCUS_CODE: u32 = 0x66ED_2B32; // joaat("heatwave_pause_focus")
static INJECTED_TXD: AtomicBool = AtomicBool::new(false);
static SAVED_STOCK_TXD: AtomicUsize = AtomicUsize::new(0);
static SAVED_ORIG_CODES: AtomicUsize = AtomicUsize::new(0);
static SAVED_ORIG_ENTRIES: AtomicUsize = AtomicUsize::new(0);
static SAVED_ORIG_COUNT_C: AtomicU32 = AtomicU32::new(0);
static SAVED_ORIG_COUNT_E: AtomicU32 = AtomicU32::new(0);
static ORIG_TXD_DTOR: AtomicUsize = AtomicUsize::new(0);
static TXD_DTOR_HOOKED: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn safe_txd_dtor(this: usize, flags: u32) -> usize {
    let saved = SAVED_STOCK_TXD.load(Ordering::Acquire);
    if saved != 0 && this == saved {
        // Restore the engine's original dictionary arrays before teardown so
        // the game's allocator frees its own memory cleanly.
        let orig_codes = SAVED_ORIG_CODES.load(Ordering::Acquire);
        let orig_entries = SAVED_ORIG_ENTRIES.load(Ordering::Acquire);
        let orig_cc = SAVED_ORIG_COUNT_C.load(Ordering::Acquire);
        let orig_ce = SAVED_ORIG_COUNT_E.load(Ordering::Acquire);
        ptr::write_unaligned((this + 0x20) as *mut usize, orig_codes);
        ptr::write_unaligned((this + 0x28) as *mut u32, orig_cc);
        ptr::write_unaligned((this + 0x30) as *mut usize, orig_entries);
        ptr::write_unaligned((this + 0x38) as *mut u32, orig_ce);
        SAVED_STOCK_TXD.store(0, Ordering::Release);
        INJECTED_TXD.store(false, Ordering::Release);
    }
    type DtorFn = extern "C" fn(usize, u32) -> usize;
    let orig: DtorFn = std::mem::transmute(ORIG_TXD_DTOR.load(Ordering::Acquire));
    orig(this, flags)
}

static CLONED_VTBL_PTR: AtomicUsize = AtomicUsize::new(0);

unsafe fn install_stock_txd_dtor_guard(stock_txd: usize) {
    let cur_vtbl = ptr::read_unaligned(stock_txd as *const *const usize);
    if cur_vtbl.is_null() || !valid_ptr(cur_vtbl as usize) {
        return;
    }
    let existing = CLONED_VTBL_PTR.load(Ordering::Acquire);
    if existing != 0 && cur_vtbl as usize == existing {
        return;
    }
    if existing == 0 {
        let orig = ptr::read_unaligned(cur_vtbl);
        if orig == 0 {
            return;
        }
        // Clone the dictionary vtable once and reuse it on any reloaded stock_txd instance.
        let mut cloned = [0usize; 16];
        for (i, slot) in cloned.iter_mut().enumerate() {
            *slot = ptr::read_unaligned(cur_vtbl.add(i));
        }
        ORIG_TXD_DTOR.store(orig, Ordering::Release);
        cloned[0] = safe_txd_dtor as *const () as usize;
        let leaked = Box::leak(Box::new(cloned));
        let ptr_u = leaked.as_ptr() as usize;
        CLONED_VTBL_PTR.store(ptr_u, Ordering::Release);
        ptr::write_unaligned(stock_txd as *mut usize, ptr_u);
        TXD_DTOR_HOOKED.store(true, Ordering::Release);
    } else {
        ptr::write_unaligned(stock_txd as *mut usize, existing);
    }
}

unsafe fn get_fwtxd(game_base: usize, slot_idx: u32) -> usize {
    type GetSlotFn = extern "C" fn(store: usize, slot: u32) -> *const usize;
    let get_slot: GetSlotFn = std::mem::transmute(game_base + GET_TXD_FN_RVA);
    let slot_ptr = get_slot(game_base + TXD_STORE_RVA, slot_idx);
    if slot_ptr.is_null() {
        return 0;
    }
    *slot_ptr
}

/// Injects our two `grcTexture*` sprites (`NORM_CODE`, `FOCUS_CODE`) directly into
/// GTA 6's stock Pause Menu `pgDictionary<grcTexture>` (`slot 86`, `0xF12C8D5E71C5119B`)
/// in sorted `u32` order so `fwImageWidget` resolves them natively on frame 0.
unsafe fn inject_into_stock_txd(game_base: usize) -> bool {
    if INJECTED_TXD.load(Ordering::Acquire) {
        return true;
    }
    let norm_key = ICON_NORM_KEY.load(Ordering::Acquire);
    let focus_key = ICON_FOCUS_KEY.load(Ordering::Acquire);
    let Some(stock_slot) = txd_map_find(game_base, STOCK_PAUSE_TXD) else {
        log_msg("fwTxd inject: stock slot missing");
        return false;
    };
    let Some(norm_slot) = txd_map_find(game_base, norm_key) else {
        log_msg("fwTxd inject: norm slot missing");
        return false;
    };
    let Some(focus_slot) = txd_map_find(game_base, focus_key) else {
        log_msg("fwTxd inject: focus slot missing");
        return false;
    };
    let stock_txd = get_fwtxd(game_base, stock_slot);
    let norm_txd = get_fwtxd(game_base, norm_slot);
    let focus_txd = get_fwtxd(game_base, focus_slot);
    if stock_txd == 0 || norm_txd == 0 || focus_txd == 0 {
        log_msg("fwTxd inject: null fwTxd*");
        return false;
    }
    let norm_entries = ptr::read_unaligned((norm_txd + 0x30) as *const *const u64);
    let focus_entries = ptr::read_unaligned((focus_txd + 0x30) as *const *const u64);
    let norm_tex = ptr::read_unaligned(norm_entries);
    let focus_tex = ptr::read_unaligned(focus_entries);
    if norm_tex == 0 || focus_tex == 0 {
        log_msg("fwTxd inject: null grcTexture*");
        return false;
    }

    let codes_ptr = ptr::read_unaligned((stock_txd + 0x20) as *const *const u32);
    let entries_ptr = ptr::read_unaligned((stock_txd + 0x30) as *const *const u64);
    let old_cnt = ptr::read_unaligned((stock_txd + 0x28) as *const u16) as usize;
    if codes_ptr.is_null() || entries_ptr.is_null() || old_cnt == 0 || old_cnt > 256 {
        log_msg(&format!("fwTxd inject: unexpected stock count {old_cnt}"));
        return false;
    }

    // Build a sorted 48-entry dictionary (all 46 stock sprites + our 2 Heatwave sprites).
    let mut items: Vec<(u32, u64)> = Vec::with_capacity(old_cnt + 2);
    for i in 0..old_cnt {
        let c = ptr::read_unaligned(codes_ptr.add(i));
        let p = ptr::read_unaligned(entries_ptr.add(i));
        if c != NORM_CODE && c != FOCUS_CODE {
            items.push((c, p));
        }
    }
    items.push((NORM_CODE, norm_tex));
    items.push((FOCUS_CODE, focus_tex));
    items.sort_by_key(|&(c, _)| c);
    let new_cnt = items.len();

    let orig_cc = ptr::read_unaligned((stock_txd + 0x28) as *const u32);
    let orig_ce = ptr::read_unaligned((stock_txd + 0x38) as *const u32);
    SAVED_ORIG_CODES.store(codes_ptr as usize, Ordering::Release);
    SAVED_ORIG_ENTRIES.store(entries_ptr as usize, Ordering::Release);
    SAVED_ORIG_COUNT_C.store(orig_cc, Ordering::Release);
    SAVED_ORIG_COUNT_E.store(orig_ce, Ordering::Release);
    SAVED_STOCK_TXD.store(stock_txd, Ordering::Release);
    install_stock_txd_dtor_guard(stock_txd);

    let mut new_codes: Vec<u32> = Vec::with_capacity(new_cnt);
    let mut new_entries: Vec<u64> = Vec::with_capacity(new_cnt);
    for &(c, p) in &items {
        new_codes.push(c);
        new_entries.push(p);
    }
    let codes_box = new_codes.into_boxed_slice();
    let entries_box = new_entries.into_boxed_slice();
    let new_codes_ptr = Box::into_raw(codes_box) as *const u32;
    let new_entries_ptr = Box::into_raw(entries_box) as *const u64;
    let new_cc = ((new_cnt as u32) & 0xFFFF) | (((new_cnt as u32) & 0xFFFF) << 16);
    ptr::write_unaligned((stock_txd + 0x20) as *mut usize, new_codes_ptr as usize);
    ptr::write_unaligned((stock_txd + 0x28) as *mut u32, new_cc);
    ptr::write_unaligned((stock_txd + 0x30) as *mut usize, new_entries_ptr as usize);
    ptr::write_unaligned((stock_txd + 0x38) as *mut u32, new_cc);

    INJECTED_TXD.store(true, Ordering::Release);
    log_msg(&format!(
        "fwTxd SAFE-48 INSTALLED! slot={stock_slot} ({old_cnt}->{new_cnt}) stock=0x{stock_txd:X} guard={}",
        TXD_DTOR_HOOKED.load(Ordering::Acquire)
    ));
    true
}

const VISE_IS_CONTAINER_RVA: usize = 0x1333C0;

#[inline]
fn valid_ptr(p: usize) -> bool {
    p >= 0x1_0000 && p < 0x0000_7FFF_FFFF_0000 && (p & 7) == 0
}

unsafe fn swap_heatwave_icon_hash(mgr: *const u8, game_base: usize, widget: *mut u8, depth: usize, found: &mut usize) {
    if widget.is_null() || !valid_ptr(widget as usize) || depth > 8 || *found >= 2 {
        return;
    }
    let vtbl = ptr::read_unaligned(widget as *const usize);
    if vtbl == game_base.wrapping_add(STOCK_ICON_VTABLE_OFF) {
        let txd = ptr::read_unaligned(widget.add(0x188) as *const u64);
        if txd == STOCK_PAUSE_TXD {
            let hash = ptr::read_unaligned(widget.add(0x190) as *const u32);
            let is_focus = STOCK_ICON_PAIRS.iter().any(|&(_, f)| f == hash);
            let is_norm = STOCK_ICON_PAIRS.iter().any(|&(n, _)| n == hash);
            if is_focus || is_norm {
                let new_hash = if is_focus { FOCUS_CODE } else { NORM_CODE };
                // Keep widget+0x188 = STOCK_PAUSE_TXD (0xF12C8D5E71C5119B) so GTA 6 uses its
                // native Pause Menu dictionary, and point only the sprite hash at our injected entry!
                ptr::write_unaligned(widget.add(0x190) as *mut u32, new_hash);
                *found += 1;
                log_msg(&format!(
                    "native icon bound: widget={widget:p} 0x{hash:08X} -> 0x{new_hash:08X} (focus={is_focus})"
                ));
            }
        }
        return;
    }
    // Use vise_core's exact is_container(mgr, widget) check before reading +0x16C/+0x170!
    let vise_base = VISE_BASE.load(Ordering::Acquire);
    if vise_base == 0 {
        return;
    }
    type IsContainerFn = extern "C" fn(mgr: *const u8, widget: *const u8) -> u8;
    let is_container: IsContainerFn = std::mem::transmute(vise_base + VISE_IS_CONTAINER_RVA);
    if is_container(mgr, widget) == 0 {
        return;
    }
    let children = ptr::read_unaligned(widget.add(0x170) as *const *const *mut u8);
    if children.is_null() || !valid_ptr(children as usize) {
        return;
    }
    let count = ptr::read_unaligned(widget.add(0x16C) as *const u32) as usize;
    if count == 0 || count > 256 {
        return;
    }
    for i in 0..count {
        if *found >= 2 {
            break;
        }
        let child = ptr::read_unaligned(children.add(i));
        swap_heatwave_icon_hash(mgr, game_base, child, depth + 1, found);
    }
}

static VISE_BASE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn probe_label_pre(mgr: *const u8, widget: *mut u8, label_hash: u32, depth: usize) {
    if depth != 0 || mgr.is_null() || widget.is_null() {
        return;
    }
    // `0x4C415251` = 1st registered plugin row (Heatwave), `0x4C415252` = 2nd (Quit).
    if label_hash != 0x4C41_5251 {
        return;
    }
    let game_base = ptr::read_unaligned(mgr.add(0x438) as *const usize);
    if !inject_into_stock_txd(game_base) {
        return;
    }
    let mut found = 0usize;
    swap_heatwave_icon_hash(mgr, game_base, widget, 0, &mut found);
    if !PROBE_DONE.swap(true, Ordering::AcqRel) {
        log_msg(&format!("native Heatwave icon wired on {found} widget(s) inside stock fwTxd"));
    }
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn probe_label_detour() {
    core::arch::naked_asm!(
        "pushfq",
        "push rax",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "sub rsp, 0x88",
        "movups [rsp + 0x20], xmm0",
        "movups [rsp + 0x30], xmm1",
        "movups [rsp + 0x40], xmm2",
        "movups [rsp + 0x50], xmm3",
        "movups [rsp + 0x60], xmm4",
        "movups [rsp + 0x70], xmm5",
        "call {pre}",
        "movups xmm0, [rsp + 0x20]",
        "movups xmm1, [rsp + 0x30]",
        "movups xmm2, [rsp + 0x40]",
        "movups xmm3, [rsp + 0x50]",
        "movups xmm4, [rsp + 0x60]",
        "movups xmm5, [rsp + 0x70]",
        "add rsp, 0x88",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "pop rax",
        "popfq",
        "jmp qword ptr [rip + {cont}]",
        pre = sym probe_label_pre,
        cont = sym PROBE_ORIG_CONT,
    );
}

unsafe fn install_probe_hook() {
    if PROBE_HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let vn: Vec<u16> = "vise_core.dll\0".encode_utf16().collect();
    let hmod = GetModuleHandleW(vn.as_ptr());
    if hmod.is_null() {
        return;
    }
    VISE_BASE.store(hmod as usize, Ordering::Release);
    let target = hmod as usize + PAUSE_LABEL_PATCH_RVA;
    let live = std::slice::from_raw_parts(target as *const u8, PAUSE_LABEL_PROLOGUE.len());
    if live != PAUSE_LABEL_PROLOGUE {
        log_msg("TXD PROBE: prologue mismatch");
        return;
    }
    let tramp = VirtualAlloc(ptr::null(), 64, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
    if tramp.is_null() {
        return;
    }
    ptr::copy_nonoverlapping(PAUSE_LABEL_PROLOGUE.as_ptr(), tramp, PAUSE_LABEL_PROLOGUE.len());
    let ret_addr = (target + PAUSE_LABEL_PROLOGUE.len()) as u64;
    let jmp = tramp.add(PAUSE_LABEL_PROLOGUE.len());
    *jmp.add(0) = 0xFF;
    *jmp.add(1) = 0x25;
    ptr::write_unaligned(jmp.add(2) as *mut u32, 0u32);
    ptr::write_unaligned(jmp.add(6) as *mut u64, ret_addr);
    PROBE_ORIG_CONT.store(tramp as usize, Ordering::Release);
    let mut old = 0u32;
    if VirtualProtect(target as *mut c_void, 16, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
        return;
    }
    let patch = target as *mut u8;
    *patch.add(0) = 0xFF;
    *patch.add(1) = 0x25;
    ptr::write_unaligned(patch.add(2) as *mut u32, 0u32);
    ptr::write_unaligned(patch.add(6) as *mut u64, probe_label_detour as *const () as u64);
    *patch.add(14) = 0x90;
    *patch.add(15) = 0x90;
    let mut dummy = 0u32;
    VirtualProtect(target as *mut c_void, 16, old, &mut dummy);
}

unsafe fn probe_txd_store(api: *const u8) {
    let ctx = host_read::<*mut c_void>(api, GUI_OFF_CTX);
    let Some(pic) = host_read::<Option<PictureRgbaFn>>(api, GUI_OFF_PICTURE_RGBA) else {
        log_msg("txd probe: picture_rgba missing");
        return;
    };
    let mut k_norm = 0u64;
    let st1 = pic(ctx, b"heatwave_pause_norm\0".as_ptr(), 64, 64, ICON_NORM_RGBA.as_ptr(), ICON_NORM_RGBA.len(), &mut k_norm);
    let mut k_focus = 0u64;
    let st2 = pic(ctx, b"heatwave_pause_focus\0".as_ptr(), 64, 64, ICON_FOCUS_RGBA.as_ptr(), ICON_FOCUS_RGBA.len(), &mut k_focus);
    if st1 == VISE_OK && k_norm != 0 {
        ICON_NORM_KEY.store(k_norm, Ordering::Release);
    }
    if st2 == VISE_OK && k_focus != 0 {
        ICON_FOCUS_KEY.store(k_focus, Ordering::Release);
    }
    log_msg(&format!("txd probe: norm=(st={st1}, key=0x{k_norm:016X}) focus=(st={st2}, key=0x{k_focus:016X})"));
    install_probe_hook();
}

struct BoundRow {
    row_id: u32,
    needs_restart: bool,
    action: RowAction,
}

enum RowAction {
    IniList {
        path: PathBuf,
        key: &'static str,
        values: &'static [&'static str],
        extra_path: Option<PathBuf>,
    },
    IniBool { path: PathBuf, key: &'static str, on_val: &'static str, off_val: &'static str },
    ToggleMod { name: String, active_dir: PathBuf, disabled_dir: PathBuf },
    InfoOnly,
    OpenF10Quick,
}

static BOUND_ROWS: Mutex<Vec<BoundRow>> = Mutex::new(Vec::new());

unsafe fn host_read<T: Copy>(host: *const u8, off: usize) -> T {
    ptr::read_unaligned(host.add(off) as *const T)
}

unsafe fn log_msg(msg: &str) {
    let host = HOST_PTR.load(Ordering::Acquire) as *const u8;
    if host.is_null() {
        return;
    }
    let ctx = host_read::<*mut c_void>(host, HOST_OFF_CTX);
    if let Some(log) = host_read::<Option<LogFn>>(host, HOST_OFF_LOG) {
        let line = format!("heatwave-menu: {msg}");
        log(ctx, VISE_LOG_INFO, ViseStrView::from_slice(&line));
    }
}

fn app_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .map(|bin| {
            if bin.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
                bin.parent().unwrap_or(&bin).to_path_buf()
            } else {
                bin
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

fn find_title_dir(root: &Path) -> PathBuf {
    let data = root.join("data");
    if let Ok(rd) = std::fs::read_dir(&data) {
        for item in rd.flatten() {
            let p = item.path();
            if p.is_dir() && p.join("settings.ini").exists() {
                return p;
            }
        }
    }
    data.join("7952987A")
}

fn read_ini(path: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('#') || t.starts_with(';') || t.is_empty() {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                return Some(v.trim().to_owned());
            }
        }
    }
    None
}

fn write_ini(path: &Path, key: &str, val: &str) {
    let mut lines: Vec<String> = std::fs::read_to_string(path)
        .map(|t| t.lines().map(str::to_owned).collect())
        .unwrap_or_default();
    let mut found = false;
    for line in &mut lines {
        let t = line.trim();
        if !t.starts_with('#') && !t.starts_with(';') {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    *line = format!("{key}={val}");
                    found = true;
                    break;
                }
            }
        }
    }
    if !found {
        lines.push(format!("{key}={val}"));
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, lines.join("\r\n") + "\r\n");
}

fn idx_of(values: &[&str], cur: Option<&str>, fallback: usize) -> usize {
    let Some(c) = cur else { return fallback };
    let lo = c.trim().to_ascii_lowercase();
    values.iter().position(|v| v.to_ascii_lowercase() == lo).unwrap_or(fallback)
}

static mut GAMEUI_API_BUF: [u8; 1024] = [0u8; 1024];

unsafe fn get_gameui_api() -> *const u8 {
    let cached = GUI_PTR.load(Ordering::Acquire) as *const u8;
    if !cached.is_null() {
        return cached;
    }
    let name: Vec<u16> = "vise_core.dll\0".encode_utf16().collect();
    let hmod = GetModuleHandleW(name.as_ptr());
    if hmod.is_null() {
        return ptr::null();
    }
    let Some(p) = GetProcAddress(hmod, b"vise_core_get_gameui_api\0".as_ptr()) else {
        log_msg("vise_core_get_gameui_api export not found");
        return ptr::null();
    };
    let f: GetGameUiApiFn = std::mem::transmute(p);
    let buf = ptr::addr_of_mut!(GAMEUI_API_BUF) as *mut u8;
    let buf_sz = std::mem::size_of::<[u8; 1024]>() as u32;
    ptr::write_bytes(buf, 0, buf_sz as usize);
    // Write size field first in case host checks out_api->size.
    ptr::write_unaligned(buf as *mut u32, buf_sz);
    let st = f(buf, buf_sz);
    let sz = host_read::<u32>(buf, GUI_OFF_SIZE) as usize;
    let ver = host_read::<u32>(buf, 0x04);
    let avail = host_read::<u32>(buf, GUI_OFF_AVAIL);
    log_msg(&format!("GameUI API: st={st}, size=0x{sz:X} ({sz}), ver={ver}, avail={avail}, need>=0x{:X}", GUI_OFF_PAGE_OPEN + 8));
    // vise_core_get_gameui_api returns non-zero (1) on success.
    if st == 0 || avail == 0 || sz < GUI_OFF_PAGE_OPEN + 8 {
        return ptr::null();
    }
    GUI_PTR.store(buf as usize, Ordering::Release);
    buf
}

#[allow(clippy::too_many_arguments)]
unsafe fn add_list_row(
    api: *const u8,
    ctx: *mut c_void,
    sec: u32,
    label: &str,
    help: &str,
    labels: &[&str],
    values: &'static [&'static str],
    default_idx: usize,
    path: PathBuf,
    key: &'static str,
    needs_restart: bool,
    extra_path: Option<PathBuf>,
) {
    let Some(row_add) = host_read::<Option<RowAddFn>>(api, GUI_OFF_ROW_ADD) else { return };
    let c_lbl = CString::new(label).unwrap_or_default();
    let c_help = CString::new(help).unwrap_or_default();
    let c_opts: Vec<CString> = labels.iter().map(|s| CString::new(*s).unwrap_or_default()).collect();
    let ptrs: Vec<*const u8> = c_opts.iter().map(|c| c.as_ptr() as *const u8).collect();
    let cur = read_ini(&path, key);
    let cur_idx = idx_of(values, cur.as_deref(), default_idx) as i32;
    let desc = ViseSettingsRowDescV1 {
        size: std::mem::size_of::<ViseSettingsRowDescV1>() as u32,
        kind: VISE_SETTINGS_ROW_LIST,
        label: c_lbl.as_ptr() as *const u8,
        help: c_help.as_ptr() as *const u8,
        int_value: cur_idx,
        int_min: 0,
        int_max: (values.len().saturating_sub(1)) as i32,
        int_step: 1,
        int_default: default_idx as i32,
        float_value: 0.0,
        float_min: 0.0,
        float_max: 1.0,
        float_step: 0.1,
        float_default: 0.0,
        options: ptrs.as_ptr(),
        option_count: ptrs.len() as u32,
        flags: 0,
    };
    let mut rid = 0u32;
    if row_add(ctx, sec, &desc, &mut rid) == VISE_OK && rid != 0 {
        BOUND_ROWS.lock().unwrap().push(BoundRow {
            row_id: rid,
            needs_restart,
            action: RowAction::IniList { path, key, values, extra_path },
        });
    }
}

unsafe fn add_bool_row(
    api: *const u8,
    ctx: *mut c_void,
    sec: u32,
    label: &str,
    help: &str,
    initial: bool,
    needs_restart: bool,
    action: RowAction,
) {
    let Some(row_add) = host_read::<Option<RowAddFn>>(api, GUI_OFF_ROW_ADD) else { return };
    let c_lbl = CString::new(label).unwrap_or_default();
    let c_help = CString::new(help).unwrap_or_default();
    let desc = ViseSettingsRowDescV1 {
        size: std::mem::size_of::<ViseSettingsRowDescV1>() as u32,
        kind: VISE_SETTINGS_ROW_BOOL,
        label: c_lbl.as_ptr() as *const u8,
        help: c_help.as_ptr() as *const u8,
        int_value: i32::from(initial),
        int_min: 0,
        int_max: 1,
        int_step: 1,
        int_default: i32::from(initial),
        float_value: 0.0,
        float_min: 0.0,
        float_max: 1.0,
        float_step: 0.1,
        float_default: 0.0,
        options: ptr::null(),
        option_count: 0,
        flags: 0,
    };
    let mut rid = 0u32;
    if row_add(ctx, sec, &desc, &mut rid) == VISE_OK && rid != 0 {
        BOUND_ROWS.lock().unwrap().push(BoundRow { row_id: rid, needs_restart, action });
    }
}

unsafe fn add_action_row(api: *const u8, ctx: *mut c_void, sec: u32, label: &str, help: &str, action: RowAction) {
    let Some(row_add) = host_read::<Option<RowAddFn>>(api, GUI_OFF_ROW_ADD) else { return };
    let c_lbl = CString::new(label).unwrap_or_default();
    let c_help = CString::new(help).unwrap_or_default();
    let desc = ViseSettingsRowDescV1 {
        size: std::mem::size_of::<ViseSettingsRowDescV1>() as u32,
        kind: VISE_SETTINGS_ROW_ACTION,
        label: c_lbl.as_ptr() as *const u8,
        help: c_help.as_ptr() as *const u8,
        int_value: 0,
        int_min: 0,
        int_max: 0,
        int_step: 1,
        int_default: 0,
        float_value: 0.0,
        float_min: 0.0,
        float_max: 1.0,
        float_step: 0.1,
        float_default: 0.0,
        options: ptr::null(),
        option_count: 0,
        flags: 0,
    };
    let mut rid = 0u32;
    if row_add(ctx, sec, &desc, &mut rid) == VISE_OK && rid != 0 {
        BOUND_ROWS.lock().unwrap().push(BoundRow { row_id: rid, needs_restart: false, action });
    }
}

unsafe fn build_heatwave_page(api: *const u8) -> u32 {
    let ctx = host_read::<*mut c_void>(api, GUI_OFF_CTX);
    let Some(create) = host_read::<Option<PageCreateFn>>(api, GUI_OFF_PAGE_CREATE) else { return 0 };
    let Some(tab_add) = host_read::<Option<TabAddFn>>(api, GUI_OFF_TAB_ADD) else { return 0 };
    let Some(sec_add) = host_read::<Option<SecAddFn>>(api, GUI_OFF_SECTION_ADD) else { return 0 };

    let mut page_id = 0u32;
    log_msg("step: calling settings_page_create");
    let st_c = create(ctx, b"HEATWAVE\0".as_ptr(), &mut page_id);
    log_msg(&format!("step: settings_page_create -> st={st_c} id={page_id}"));
    if st_c != VISE_OK || page_id == 0 {
        return 0;
    }

    let root = app_root();
    let hw_ini = root.join("heatwave.ini");
    let title_dir = find_title_dir(&root);
    let settings_ini = title_dir.join("settings.ini");
    let ms_ini = title_dir.join("menu_style.ini");
    let opt_ini = root.join("options.ini");

    // ---- Tab 1: GENERAL (mirrors WingVIn layout) ----
    let mut t_gen = 0u32;
    log_msg("step: calling tab_add(GENERAL)");
    if tab_add(ctx, page_id, b"GENERAL\0".as_ptr(), &mut t_gen) == VISE_OK && t_gen != 0 {
        log_msg(&format!("step: tab_add(GENERAL) ok id={t_gen}"));
        let mut s_game = 0u32;
        if sec_add(ctx, t_gen, b"GAME\0".as_ptr(), &mut s_game) == VISE_OK {
            let fp_on = read_ini(&settings_ini, "first_person").is_some_and(|v| v.eq_ignore_ascii_case("on"));
            add_bool_row(api, ctx, s_game, "First Person", "View from the character's eyes (applies live; F7 in game).", fp_on, false, RowAction::IniBool {
                path: settings_ini.clone(), key: "first_person", on_val: "on", off_val: "off",
            });
            static HUD_SC: &[&str] = &["50%", "75%", "100%", "125%", "150%"];
            add_list_row(api, ctx, s_game, "HUD Scale", "Radar and HUD size (bottom left). Applies live.", &["50%", "75%", "100%", "125%", "150%"], HUD_SC, 2, settings_ini.clone(), "hud_scale", false, None);
            static HUD_PL: &[&str] = &["default", "centered", "screen edges"];
            add_list_row(api, ctx, s_game, "HUD Placement", "Radar placement on ultrawide monitors. Applies live.", &["Default", "Centered", "Screen Edges"], HUD_PL, 0, settings_ini.clone(), "hud_placement", false, None);
        }
    }

    // ---- Tab 2: DISPLAY ----
    let mut t_disp = 0u32;
    if tab_add(ctx, page_id, b"DISPLAY\0".as_ptr(), &mut t_disp) == VISE_OK && t_disp != 0 {
        let mut s_d = 0u32;
        if sec_add(ctx, t_disp, b"WINDOW & PICTURE\0".as_ptr(), &mut s_d) == VISE_OK {
            static DM_VALS: &[&str] = &["windowed", "borderless", "fullscreen"];
            add_list_row(api, ctx, s_d, "Display Mode", "Windowed / Borderless apply live. Fullscreen needs restart.", &["Windowed", "Borderless", "Fullscreen"], DM_VALS, 1, ms_ini.clone(), "display_mode", false, None);

            static EV_VALS: &[&str] = &["default", "-1.0", "-0.5", "0.0", "+0.5", "+1.0"];
            add_list_row(api, ctx, s_d, "Exposure (EV)", "Live brightness offset in EV. Applies live.", &["Default", "-1.0", "-0.5", "0.0", "+0.5", "+1.0"], EV_VALS, 0, settings_ini.clone(), "exposure", false, None);

            static GAMMA_VALS: &[&str] = &["default", "10", "12", "14", "15", "16", "18", "20", "24"];
            add_list_row(api, ctx, s_d, "Gamma", "Picture gamma (default 15 = 2.4). Applies live.", &["Default", "10", "12", "14", "15", "16", "18", "20", "24"], GAMMA_VALS, 0, settings_ini.clone(), "gamma", false, None);

            static SYNC_VALS: &[&str] = &["default", "1", "2", "3", "4"];
            add_list_row(api, ctx, s_d, "Sync Interval", "Display refreshes per frame when FPS cap is 0. Applies live.", &["Default", "1", "2", "3", "4"], SYNC_VALS, 0, settings_ini.clone(), "sync_interval", false, None);
        }
    }

    // ---- Tab 3: GRAPHICS ----
    let mut t_gfx = 0u32;
    if tab_add(ctx, page_id, b"GRAPHICS\0".as_ptr(), &mut t_gfx) == VISE_OK && t_gfx != 0 {
        let mut s_g = 0u32;
        if sec_add(ctx, t_gfx, b"PERFORMANCE & UPSCALING\0".as_ptr(), &mut s_g) == VISE_OK {
            static FPS_VALS: &[&str] = &["30", "40", "60", "120", "240"];
            add_list_row(api, ctx, s_g, "Frame Rate Limit", "Maximum target FPS. Applies live.", &["30 FPS", "40 FPS", "60 FPS", "120 FPS", "240 FPS"], FPS_VALS, 2, settings_ini.clone(), "frame_rate", false, Some(opt_ini.clone()));

            static UP_VALS: &[&str] = &["off", "fsr", "dlss"];
            add_list_row(api, ctx, s_g, "Upscaler [Restart]", "Off (Native), FSR, or DLSS. Restart required to apply.", &["Off", "FSR", "DLSS"], UP_VALS, 0, hw_ini.clone(), "upscaler", true, None);

            static FSR_VALS: &[&str] = &["4.1", "3.1", "2.3"];
            add_list_row(api, ctx, s_g, "FSR Version [Restart]", "4.1 needs a recent AMD card. Restart required to apply.", &["FSR 4.1", "FSR 3.1", "FSR 2.3"], FSR_VALS, 0, hw_ini.clone(), "fsr_version", true, None);

            static Q_VALS: &[&str] = &["native", "ultra quality", "quality", "balanced", "performance"];
            add_list_row(api, ctx, s_g, "Upscaling Quality [Restart]", "Lower quality gives higher FPS. Restart required to apply.", &["Native", "Ultra Quality", "Quality", "Balanced", "Performance"], Q_VALS, 0, hw_ini.clone(), "upscaler_quality", true, None);

            static FG_VALS: &[&str] = &["off", "fsr", "dlss"];
            add_list_row(api, ctx, s_g, "Frame Generation [Restart]", "Generate intermediate frames. Restart required to apply.", &["Off", "FSR FG", "DLSS FG"], FG_VALS, 0, hw_ini.clone(), "frame_generation", true, None);
        }

        // Show NoExcuse-FG backend controls when installed in bin\fsr\ (overlay stays permanently OFF).
        let fsr_dir = root.join("bin").join("fsr");
        let ne_ini = fsr_dir.join("rdna3_mlfg.ini");
        if fsr_dir.join("fsr402_core.dll").exists() {
            let mut s_ne = 0u32;
            if sec_add(ctx, t_gfx, b"NOEXCUSE-FG (ML MFG)\0".as_ptr(), &mut s_ne) == VISE_OK {
                static NE_MODE: &[&str] = &["AUTO", "2", "3", "4", "5", "6"];
                add_list_row(api, ctx, s_ne, "MFG Mode [Restart]", "Dynamic AUTO (1.0x-6.0x) or fixed multiplier. Restart to apply.", &["Auto", "2x", "3x", "4x", "5x", "6x"], NE_MODE, 0, ne_ini.clone(), "FrameGenMode", true, None);

                let adapt_on = read_ini(&ne_ini, "DfgAdaptive").is_none_or(|v| v != "0");
                add_bool_row(api, ctx, s_ne, "Adaptive Fractional", "Smooth 1.0x-6.0x ratio instead of integer steps.", adapt_on, true, RowAction::IniBool {
                    path: ne_ini.clone(), key: "DfgAdaptive", on_val: "1", off_val: "0",
                });

                static NE_VRR: &[&str] = &["1", "2", "0"];
                add_list_row(api, ctx, s_ne, "VRR Cap", "Auto (Hz x 0.965), Off (uncapped), or Manual Hz.", &["Auto", "Off", "Manual"], NE_VRR, 0, ne_ini.clone(), "AutoVrrCap", true, None);

                static NE_QC: &[&str] = &["Off", "Auto", "Conservative", "Aggressive"];
                add_list_row(api, ctx, s_ne, "QueueCut Latency", "Adaptive render-queue trim (auto-yields to Anti-Lag 2).", &["Off", "Auto", "Conservative", "Aggressive"], NE_QC, 1, ne_ini.clone(), "QueueCut", true, None);

                let tear_on = read_ini(&ne_ini, "TearFree").is_some_and(|v| v == "1");
                add_bool_row(api, ctx, s_ne, "Tear-Free Mailbox", "Strip ALLOW_TEARING for non-VRR scanout.", tear_on, true, RowAction::IniBool {
                    path: ne_ini.clone(), key: "TearFree", on_val: "1", off_val: "0",
                });

                let hudfix_on = read_ini(&ne_ini, "HudFix").is_none_or(|v| v != "0");
                add_bool_row(api, ctx, s_ne, "HUD-Fix", "Transfer crisp HUD onto 3x-6x generated frames.", hudfix_on, true, RowAction::IniBool {
                    path: ne_ini.clone(), key: "HudFix", on_val: "1", off_val: "0",
                });

                let depth_on = read_ini(&ne_ini, "DepthAwareMfg").is_some_and(|v| v == "1");
                add_bool_row(api, ctx, s_ne, "Depth-Aware MFG", "3D Z-buffer depth-cliff & parallax guard.", depth_on, true, RowAction::IniBool {
                    path: ne_ini.clone(), key: "DepthAwareMfg", on_val: "1", off_val: "0",
                });

                let halo_on = read_ini(&ne_ini, "FgGuardMfg").is_some_and(|v| v == "1");
                add_bool_row(api, ctx, s_ne, "Halo Guard", "Foreground/head guard on fast camera pans.", halo_on, true, RowAction::IniBool {
                    path: ne_ini.clone(), key: "FgGuardMfg", on_val: "1", off_val: "0",
                });

                let ag_on = read_ini(&ne_ini, "AntiGhostMfg").is_some_and(|v| v == "1");
                add_bool_row(api, ctx, s_ne, "Anti-Ghost MFG", "Forward-backward flow & disocclusion snap.", ag_on, true, RowAction::IniBool {
                    path: ne_ini.clone(), key: "AntiGhostMfg", on_val: "1", off_val: "0",
                });

                static NE_RDNA2: &[&str] = &["3", "2", "1", "0"];
                add_list_row(api, ctx, s_ne, "RDNA 2 Profile", "RX 6000 shader precision/speed (ignored on RDNA 3/4).", &["Fast", "Balanced", "Quality", "Native"], NE_RDNA2, 0, ne_ini.clone(), "RDNA2Int8", true, None);

                static NE_SCALE: &[&str] = &["0", "100", "75", "50"];
                add_list_row(api, ctx, s_ne, "Neural Scale", "Neural pyramid scale override (0 = Auto).", &["Auto", "100%", "75%", "50%"], NE_SCALE, 0, ne_ini.clone(), "NeuralScale", true, None);
            }
        }
    }

    // ---- Tab 4: OVERLAYS ----
    let mut t_ov = 0u32;
    if tab_add(ctx, page_id, b"OVERLAYS\0".as_ptr(), &mut t_ov) == VISE_OK && t_ov != 0 {
        let mut s_ov = 0u32;
        if sec_add(ctx, t_ov, b"PERFORMANCE OVERLAY\0".as_ptr(), &mut s_ov) == VISE_OK {
            static OV_VALS: &[&str] = &["off", "mini", "fps", "frame_timing", "full", "ultra"];
            add_list_row(api, ctx, s_ov, "Performance Overlay", "More detail at each step. Applies live (F9 cycles in-game).", &["Off", "Mini", "FPS", "Frame Timing", "Full", "Ultra"], OV_VALS, 0, hw_ini.clone(), "perf_overlay_type", false, None);

            static CORNER_VALS: &[&str] = &["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right"];
            add_list_row(api, ctx, s_ov, "Overlay Corner", "Where the performance overlay sits. Applies live.", &["Top Left", "Top Middle", "Top Right", "Bottom Left", "Bottom Middle", "Bottom Right"], CORNER_VALS, 2, hw_ini.clone(), "perf_overlay_corner", false, None);

            static SCALE_VALS: &[&str] = &["50", "75", "85", "90", "95", "100", "110", "120", "135", "150", "175", "200"];
            add_list_row(api, ctx, s_ov, "Overlay Size", "0.5 to 2 times the usual size. Applies live.", &["50%", "75%", "85%", "90%", "95%", "100%", "110%", "120%", "135%", "150%", "175%", "200%"], SCALE_VALS, 5, hw_ini.clone(), "perf_overlay_scale", false, None);

            static FGOP_VALS: &[&str] = &["65", "70", "75", "80", "85", "90", "95", "100"];
            add_list_row(api, ctx, s_ov, "Overlay Opacity", "Opacity of the figures and bars. Applies live.", &["65%", "70%", "75%", "80%", "85%", "90%", "95%", "100%"], FGOP_VALS, 7, hw_ini.clone(), "perf_overlay_fg_opacity", false, None);

            static OP_VALS: &[&str] = &["0", "5", "10", "15", "20", "25", "30", "35", "50", "65", "80", "95"];
            add_list_row(api, ctx, s_ov, "Background Opacity", "0% = pure transparent background. Applies live.", &["0%", "5%", "10%", "15%", "20%", "25%", "30%", "35%", "50%", "65%", "80%", "95%"], OP_VALS, 0, hw_ini.clone(), "perf_overlay_opacity", false, None);
        }
    }

    // ---- Tab 5: MODS ----
    let mut t_mods = 0u32;
    if tab_add(ctx, page_id, b"MODS\0".as_ptr(), &mut t_mods) == VISE_OK && t_mods != 0 {
        let mut s_m = 0u32;
        if sec_add(ctx, t_mods, b"INSTALLED MODS & PLUGINS\0".as_ptr(), &mut s_m) == VISE_OK {
            for (dir, exts) in [(root.join("mods"), &[".asi", ".dll"][..]), (root.join("bin").join("plugins"), &[".asi"][..])] {
                let dis = dir.join(".disabled");
                let mut entries: Vec<(String, bool)> = Vec::new();
                for (folder, en) in [(&dir, true), (&dis, false)] {
                    if let Ok(rd) = std::fs::read_dir(folder) {
                        for item in rd.flatten() {
                            let p = item.path();
                            if !p.is_file() { continue; }
                            let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
                            let lo = name.to_ascii_lowercase();
                            if lo.ends_with(".bak") || lo.ends_with(".vise-bak") { continue; }
                            if !exts.iter().any(|e| lo.ends_with(e)) { continue; }
                            if matches!(lo.as_str(), "vicehook.dll" | "just-quit.asi" | "vise-luau.asi" | "heatwave-menu.asi") {
                                continue;
                            }
                            entries.push((name.to_owned(), en));
                        }
                    }
                }
                entries.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
                for (name, enabled) in entries {
                    let lbl = format!("{name} [Restart]");
                    add_bool_row(api, ctx, s_m, &lbl, "Toggle mod ON/OFF. Restart required to apply.", enabled, true, RowAction::ToggleMod {
                        name,
                        active_dir: dir.clone(),
                        disabled_dir: dis.clone(),
                    });
                }
            }
            add_action_row(api, ctx, s_m, "BogdyMenu (F2 / RB+Left)", "Press F2 or RB + D-Pad Left in-game to open BogdyMenu.", RowAction::InfoOnly);
        }
    }

    // ---- Tab 6: SYSTEM ----
    let mut t_sys = 0u32;
    if tab_add(ctx, page_id, b"SYSTEM\0".as_ptr(), &mut t_sys) == VISE_OK && t_sys != 0 {
        let mut s_sys = 0u32;
        if sec_add(ctx, t_sys, b"QUICK TOOLS\0".as_ptr(), &mut s_sys) == VISE_OK {
            add_action_row(api, ctx, s_sys, "Open Live F10 Quick Menu", "Opens Heatwave's instant live overlay/controls menu.", RowAction::OpenF10Quick);
        }
    }

    log_msg(&format!("built native HEATWAVE page id={page_id}"));
    page_id
}

fn send_live_cmd(key: &str, val: &str) {
    let p = app_root().join("bin").join(".hw_live.cmd");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        use std::io::Write;
        let _ = writeln!(f, "{key}={val}");
    }
}

unsafe fn poll_rows(api: *const u8) -> bool {
    let ctx = host_read::<*mut c_void>(api, GUI_OFF_CTX);
    let Some(poll) = host_read::<Option<RowPollFn>>(api, GUI_OFF_ROW_POLL) else { return false };
    let set_help = host_read::<Option<RowSetHelpFn>>(api, GUI_OFF_ROW_SET_HELP);
    let rows = BOUND_ROWS.lock().unwrap();
    let mut any_ok = false;
    for br in rows.iter() {
        let mut iv = 0i32;
        let mut fv = 0f32;
        let mut changed = 0i32;
        let st = poll(ctx, br.row_id, &mut iv, &mut fv, &mut changed);
        if st != VISE_OK {
            continue;
        }
        any_ok = true;
        if changed == 0 {
            continue;
        }
        match &br.action {
            RowAction::IniList { path, key, values, extra_path } => {
                let idx = (iv.max(0) as usize).min(values.len().saturating_sub(1));
                let val = values[idx];
                write_ini(path, key, val);
                if let Some(ep) = extra_path {
                    write_ini(ep, key, val);
                }
                if !br.needs_restart {
                    send_live_cmd(key, val);
                }
                log_msg(&format!("applied {key} = {val}{}", if br.needs_restart { " (restart required)" } else { "" }));
            }
            RowAction::IniBool { path, key, on_val, off_val } => {
                let v = if iv != 0 { *on_val } else { *off_val };
                write_ini(path, key, v);
                if !br.needs_restart {
                    send_live_cmd(key, v);
                }
                log_msg(&format!("applied {key} = {v}{}", if br.needs_restart { " (restart required)" } else { "" }));
            }
            RowAction::ToggleMod { name, active_dir, disabled_dir } => {
                let (from, to) = if iv != 0 {
                    (disabled_dir.join(name), active_dir.join(name))
                } else {
                    (active_dir.join(name), disabled_dir.join(name))
                };
                if let Some(p) = to.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let _ = std::fs::rename(&from, &to);
                log_msg(&format!("toggled mod {name} -> {} (restart required)", if iv != 0 { "ON" } else { "OFF" }));
            }
            RowAction::OpenF10Quick => {
                keybd_event(VK_F10 as u8, 0, 0, 0);
                keybd_event(VK_F10 as u8, 0, KEYEVENTF_KEYUP, 0);
            }
            RowAction::InfoOnly => {}
        }
        if br.needs_restart {
            if let Some(sh) = set_help {
                let msg = b"RESTART REQUIRED \xe2\x80\x94 Restart the game for this change to take effect.\0";
                let _ = sh(ctx, br.row_id, msg.as_ptr());
            }
        }
    }
    any_ok
}

fn start_live_poller() {
    if POLLER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("hw-menu-poll".into())
        .spawn(|| {
            let mut logged_ok = false;
            while !POLLER_STOP.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(60));
                if POLLER_STOP.load(Ordering::Acquire) {
                    break;
                }
                let pid = PAGE_ID.load(Ordering::Acquire);
                let api = GUI_PTR.load(Ordering::Acquire) as *const u8;
                if pid == 0 || api.is_null() {
                    continue;
                }
                let ok = unsafe { poll_rows(api) };
                if !ok {
                    unsafe {
                        log_msg("live poller: row_poll rejected off script thread; falling back to on_tick");
                    }
                    break;
                }
                if !logged_ok {
                    logged_ok = true;
                    unsafe { log_msg("live poller active (60 ms) — settings apply immediately while paused"); }
                }
            }
        });
}

extern "system" fn on_pause_select(_user: *mut c_void, _entry: ViseHandle) -> i32 {
    unsafe {
        // Call directly on the UI thread! Game script ticks are paused while the
        // Pause Menu is open, so deferring to `on_tick` never fires until unpause.
        let api = get_gameui_api();
        if !api.is_null() {
            let mut pid = PAGE_ID.load(Ordering::Acquire);
            if pid == 0 {
                pid = build_heatwave_page(api);
                PAGE_ID.store(pid, Ordering::Release);
            }
            if pid != 0 {
                start_live_poller();
                let ctx = host_read::<*mut c_void>(api, GUI_OFF_CTX);
                if let Some(popen) = host_read::<Option<PageOpenFn>>(api, GUI_OFF_PAGE_OPEN) {
                    let st = popen(ctx, pid);
                    log_msg(&format!("settings_page_open({pid}) -> {st}"));
                    if st == VISE_OK {
                        return 1;
                    }
                }
            }
        }
        // Fallback if settings_page_open is unavailable on this build.
        OPEN_REQUESTED.store(true, Ordering::Release);
    }
    1 // consume accept so stock GTA 6 Settings never fires
}

static REGISTERED_DELAY: AtomicU32 = AtomicU32::new(0);

extern "system" fn on_tick(_user: *mut c_void, _dt: f64) {
    unsafe {
        // Phase 1: Wait until boot/loading settles (180 ticks) before registering the Pause Menu row.
        if !BUILT.load(Ordering::Acquire) {
            let left = REGISTERED_DELAY.load(Ordering::Relaxed);
            if left > 0 {
                REGISTERED_DELAY.store(left - 1, Ordering::Relaxed);
                return;
            }
            let host = HOST_PTR.load(Ordering::Acquire) as *const u8;
            if host.is_null() {
                return;
            }
            BUILT.store(true, Ordering::Release);
            let api = get_gameui_api();
            if !api.is_null() {
                probe_txd_store(api);
            }
            let ctx = host_read::<*mut c_void>(host, HOST_OFF_CTX);
            if let Some(reg) = host_read::<Option<RegPauseFn>>(host, HOST_OFF_REG_PAUSE) {
                let mut h = ViseHandle::default();
                let mut status = -1;
                for (icon_kind, icon_index) in [
                    (VISE_PAUSE_ICON_STOCK, HEATWAVE_STOCK_ICON_ARG),
                    (VISE_PAUSE_ICON_DEFAULT, 0u32),
                ] {
                    for flags in [VISE_PAUSE_ENTRY_FLAG_TOP_LEVEL, 0u32] {
                        let desc = VisePauseEntryDescV1 {
                            size: std::mem::size_of::<VisePauseEntryDescV1>() as u32,
                            flags,
                            label: ViseStrView::from_str("Heatwave"),
                            on_select: Some(on_pause_select),
                            on_command: None,
                            user: ptr::null_mut(),
                            icon_kind,
                            icon_index,
                            icon_key: 0,
                        };
                        status = reg(ctx, &desc, &mut h);
                        if status == VISE_OK {
                            *PAUSE_HANDLE.lock().unwrap() = h;
                            log_msg(&format!("registered Pause Menu row 'Heatwave' (flags={flags}, icon={icon_kind}/{icon_index})"));
                            break;
                        }
                    }
                    if status == VISE_OK {
                        break;
                    }
                }
                if status != VISE_OK {
                    log_msg(&format!("register_pause_entry failed: {status}"));
                }
            }
            return;
        }

        // Phase 2: Lazily create and open the HEATWAVE page ONLY when clicked in Pause Menu.
        if OPEN_REQUESTED.swap(false, Ordering::AcqRel) {
            let api = get_gameui_api();
            if !api.is_null() {
                let mut pid = PAGE_ID.load(Ordering::Acquire);
                if pid == 0 {
                    pid = build_heatwave_page(api);
                    PAGE_ID.store(pid, Ordering::Release);
                }
                if pid != 0 {
                    let ctx = host_read::<*mut c_void>(api, GUI_OFF_CTX);
                    if let Some(pclose) = host_read::<Option<PauseCloseFn>>(api, GUI_OFF_PAUSE_CLOSE) {
                        let _ = pclose(ctx);
                    }
                    if let Some(popen) = host_read::<Option<PageOpenFn>>(api, GUI_OFF_PAGE_OPEN) {
                        let st = popen(ctx, pid);
                        log_msg(&format!("settings_page_open({pid}) -> {st}"));
                        if st != VISE_OK {
                            keybd_event(VK_F10 as u8, 0, 0, 0);
                            keybd_event(VK_F10 as u8, 0, KEYEVENTF_KEYUP, 0);
                        }
                    }
                }
            }
            return;
        }

        // Phase 3: ALWAYS poll rows once the page exists (do NOT gate on `is_open`,
        // because script ticks are paused while the menu is open — by the time ticks
        // resume after closing Pause, `is_open` is already 0!).
        let pid = PAGE_ID.load(Ordering::Acquire);
        let api = GUI_PTR.load(Ordering::Acquire) as *const u8;
        if pid != 0 && !api.is_null() {
            start_live_poller();
            let _ = poll_rows(api);
        }
    }
}

#[no_mangle]
pub extern "system" fn vise_plugin_init(host: *const u8, info: *mut VisePluginInfoV1) -> i32 {
    if host.is_null() || info.is_null() {
        return -1;
    }
    unsafe {
        (*info).size = std::mem::size_of::<VisePluginInfoV1>() as u32;
        (*info).abi_major = 1;
        (*info).abi_minor = 9;
        (*info).name = ViseStrView::from_str("heatwave-menu");
        (*info).version = ViseStrView::from_str("1.2.1");
        (*info).author = ViseStrView::from_str("Heatwave");
        HOST_PTR.store(host as usize, Ordering::Release);

        let ctx = host_read::<*mut c_void>(host, HOST_OFF_CTX);
        if let Some(reg_tick) = host_read::<Option<RegTickFn>>(host, HOST_OFF_REG_TICK) {
            let mut h = ViseHandle::default();
            if reg_tick(ctx, on_tick, ptr::null_mut(), &mut h) == VISE_OK {
                *TICK_HANDLE.lock().unwrap() = h;
            }
        }
        log_msg("initialized — native HEATWAVE pause menu page ready on first tick");
    }
    VISE_OK
}

#[no_mangle]
pub extern "system" fn vise_plugin_shutdown(_host: *const u8) {
    POLLER_STOP.store(true, Ordering::Release);
    unsafe {
        let host = HOST_PTR.load(Ordering::Acquire) as *const u8;
        if !host.is_null() {
            let ctx = host_read::<*mut c_void>(host, HOST_OFF_CTX);
            let th = *TICK_HANDLE.lock().unwrap();
            if th.value != 0 {
                if let Some(unreg) = host_read::<Option<UnregTickFn>>(host, HOST_OFF_UNREG_TICK) {
                    let _ = unreg(ctx, th);
                }
            }
            let ph = *PAUSE_HANDLE.lock().unwrap();
            if ph.value != 0 {
                if let Some(unreg) = host_read::<Option<UnregPauseFn>>(host, HOST_OFF_UNREG_PAUSE) {
                    let _ = unreg(ctx, ph);
                }
            }
        }
        let api = GUI_PTR.load(Ordering::Acquire) as *const u8;
        let pid = PAGE_ID.swap(0, Ordering::AcqRel);
        if !api.is_null() && pid != 0 {
            let ctx = host_read::<*mut c_void>(api, GUI_OFF_CTX);
            if let Some(destroy) = host_read::<Option<PageDestroyFn>>(api, GUI_OFF_PAGE_DESTROY) {
                let _ = destroy(ctx, pid);
            }
        }
    }
}
