//! AMD FSR in place of the title's FidelityFX upscaler: the second answer
//! of [`crate::dlss`], whose four entry points pass a context made for FSR
//! here. The title's descriptions are FidelityFX's public API, the same
//! structures AMD's PC runtime takes ([`crate::ffx`]), so FSR is the title's
//! own calls passed on with what names the console replaced by the host's:
//! the backend description, the command list and the resources.
//!
//! The runtime picks the newest upscaler the card has (FSR 4 on the AMD
//! cards that have it, else FSR 3.1); [`version`] says which.
//!
//! The third answer of [`crate::dlss`], DittoSR, is the same path on its
//! own runtime ([`ffx::Library::Ditto`]): a context remembers the runtime
//! that made it, and its queries and dispatches go to that one.
//!
//! AMD's documents ask that every input be readable by a compute shader
//! when the dispatch is recorded, and the output writable
//! (`super-resolution-upscaler.md`, "Input resources"). A title texture's
//! host texture is driven by enhanced barriers alone (`crate::barriers`),
//! and is in the layout the title's barriers leave it in: the state the
//! title states in the description. So each resource is stated as the
//! title states it where that holds the read or unordered access the
//! runtime needs; one stated without (the title's reactive and
//! transparency masks, left as its mask pass wrote them,
//! `gctx_ffx_dispatch_pass_q`) is moved for the
//! dispatch and back by a transition of the title's kind
//! ([`crate::barriers::title_transition`]). Not known, the SDK having no
//! backend source: whether the runtime records barriers of its own on what
//! it is handed.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::ffx::{self, Header};
use crate::object::This;

/// `ffxCreateContextDescUpscale`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    message: Option<Message>,
}

/// `ffxCreateContextDescUpscaleVersion`: the version of the headers the
/// descriptions' layout is from.
#[repr(C)]
struct UpscaleVersion {
    header: Header,
    version: u32,
}

/// `ffxApiMessage`.
type Message = unsafe extern "C" fn(kind: u32, text: *const u16);

/// `ffxDispatchDescUpscale` (its booleans as bytes, as the title writes
/// them).
#[repr(C)]
#[derive(Clone, Copy)]
struct DispatchUpscale {
    header: Header,
    command_list: *mut c_void,
    /// Colour, depth, motion vectors, exposure, reactive, transparency and
    /// composition, output.
    resources: [ffx::Resource; RESOURCE_COUNT],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    render: [u32; 2],
    upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(std::mem::size_of::<ffx::Resource>() == 0x30);
    assert!(std::mem::size_of::<CreateUpscale>() == 0x30);
    assert!(std::mem::offset_of!(DispatchUpscale, jitter) == 0x168);
    assert!(std::mem::offset_of!(DispatchUpscale, sharpness) == 0x18C);
    assert!(std::mem::offset_of!(DispatchUpscale, reset) == 0x198);
    assert!(std::mem::size_of::<DispatchUpscale>() == 0x1B0);
};

const RESOURCE_COUNT: usize = 7;
const OUTPUT: usize = 6;
/// Colour, depth, motion vectors and output must all have host resources.
const REQUIRED: [usize; 4] = [0, 1, 2, OUTPUT];

fn missing_slots<'a, T>(
    host: &[Option<T>; RESOURCE_COUNT],
    slots: &'a mut [usize; REQUIRED.len()],
) -> &'a [usize] {
    let mut count = 0;
    for i in REQUIRED {
        if host[i].is_none() {
            slots[count] = i;
            count += 1;
        }
    }
    &slots[..count]
}

/// `FFX_UPSCALE_ENABLE_*` create flags the frame generation is told.
const DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const MV_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
/// FSR's optional automatic exposure adjustment (`FFX_UPSCALE_ENABLE_AUTO_EXPOSURE`, 0x20).
const AUTO_EXPOSURE: u32 = 1 << 5;

static WITHOUT_AUTO_EXPOSURE: OnceLock<bool> = OnceLock::new();
static PRE_EXPOSURE: OnceLock<Option<f32>> = OnceLock::new();

fn parse_without_auto_exposure(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

fn without_auto_exposure() -> bool {
    *WITHOUT_AUTO_EXPOSURE.get_or_init(|| {
        parse_without_auto_exposure(std::env::var("LARP_FSR_AUTO_EXPOSURE").ok().as_deref())
    })
}

fn parse_pre_exposure(value: Option<&str>) -> Option<f32> {
    value?
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn pre_exposure_override() -> Option<f32> {
    *PRE_EXPOSURE
        .get_or_init(|| parse_pre_exposure(std::env::var("LARP_FSR_PRE_EXPOSURE").ok().as_deref()))
}

/// Each runtime's answer ([`ffx::Library`]), at the first ask.
static PREPARED: [OnceLock<Result<String, String>>; 2] = [const { OnceLock::new() }; 2];

/// Makes a runtime ready ([`crate::ffx::prepare`]) and checks that it
/// offers an upscaler on the host device. Ok: the line to print; Err: why
/// it is not used.
pub fn prepare(library: ffx::Library) -> Result<String, String> {
    PREPARED[library as usize]
        .get_or_init(|| {
            let line = ffx::prepare(library)?;
            if ffx::versions(library, ffx::CREATE_UPSCALE).is_empty() {
                return Err(format!("the FidelityFX runtime offers no upscaler on this device ({line})"));
            }
            Ok(line)
        })
        .clone()
}

/// The runtime can answer: [`prepare`] found it and an upscaler.
pub fn ready(library: ffx::Library) -> bool {
    PREPARED[library as usize].get().is_some_and(Result::is_ok)
}

/// The version the last context made runs, as the runtime names it.
static RUNNING: [Mutex<Option<String>>; 2] = [const { Mutex::new(None) }; 2];

/// The version that answers: the one the last context made runs, else the
/// newest the runtime offers (the one it picks).
pub fn version(library: ffx::Library) -> Option<String> {
    let running = RUNNING[library as usize].lock().unwrap_or_else(|e| e.into_inner()).clone();
    running.or_else(|| {
        if ready(library) { ffx::versions(library, ffx::CREATE_UPSCALE).into_iter().next().map(|v| v.1) } else { None }
    })
}

/// The runtime's context. Destroyed when the last share goes: the title's
/// context's, and each host list's that recorded a dispatch of it
/// ([`crate::host::HostList::hold`]), let go once it has run: the runtime
/// releases its resources at once.
struct Runtime {
    /// The runtime that made it.
    library: ffx::Library,
    /// One caller at a time (`crate::ffx::Api`).
    context: Mutex<ffx::Context>,
}

// SAFETY: the runtime's handle, used under its lock.
unsafe impl Send for Runtime {}
// SAFETY: as above.
unsafe impl Sync for Runtime {}

impl Drop for Runtime {
    fn drop(&mut self) {
        let Some(api) = ffx::api(self.library) else { return };
        let context = self.context.get_mut().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a context the runtime made, used by nothing still to run.
        let result = unsafe { (api.destroy)(context, std::ptr::null()) };
        if result != ffx::OK {
            tracing::warn!(result, upscaler = self.library.name(), "upscaler: a FidelityFX context could not be destroyed");
        }
        DESTROYED.fetch_add(1, Relaxed);
    }
}

/// The FSR side of a context the title made: the runtime's, if it made one.
pub(crate) struct Context {
    runtime: Option<Arc<Runtime>>,
}

/// Since the start: contexts made and destroyed, and refused.
static CREATED: AtomicU64 = AtomicU64::new(0);
static DESTROYED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
/// Since the last report: dispatches recorded, failed, and with nothing
/// recorded (no host list, resource or context).
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The runtime's messages, the first 50.
unsafe extern "C" fn message(kind: u32, text: *const u16) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let mut len = 0;
    // SAFETY: the runtime passes a terminated string, valid for the call.
    while unsafe { text.add(len).read() } != 0 {
        len += 1;
    }
    // SAFETY: `len` characters, read above.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    let kind = if kind == 0 { "error" } else { "warning" };
    tracing::warn!(kind, "upscaler: the FidelityFX runtime says: {}", text.trim_end());
}

/// The version description in the chain of the title's creation, if it has
/// one.
fn title_version(desc: *const u8) -> Option<u32> {
    // SAFETY: the title's description, its header first.
    let mut next = unsafe { desc.cast::<Header>().read_unaligned() }.next;
    // (The title chains two: its console backend's and the version.)
    for _ in 0..8 {
        if next.is_null() {
            return None;
        }
        // SAFETY: a description of the title's chain.
        let header = unsafe { next.read_unaligned() };
        if header.kind == ffx::CREATE_UPSCALE_VERSION {
            // SAFETY: `ffxCreateContextDescUpscaleVersion`.
            return Some(unsafe { next.cast::<UpscaleVersion>().read_unaligned() }.version);
        }
        next = header.next;
    }
    None
}

/// The title's `ffxCreateContextDescUpscale` made on the PC runtime: its
/// flags and sizes, its version description, the host device's backend in
/// place of its console's, and a message callback of ours (the title gives
/// none). Returns the context and the runtime's result; a refused context
/// has no runtime, and its dispatches record nothing.
pub(crate) fn create(library: ffx::Library, desc: *const u8) -> (Context, u32) {
    let _zone = larp_tracy::zone!("upscaler: FidelityFX context");
    let name = library.name();
    // SAFETY: the title's description of this type.
    let title = unsafe { desc.cast::<CreateUpscale>().read_unaligned() };
    let refused = |why: &str, result: u32| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::error!(
            result,
            "{name}: the title's upscaler context was not made: {why}; its dispatches record nothing and the output \
             keeps what it had"
        );
        (Context { runtime: None }, if result == ffx::OK { ffx::ERROR } else { result })
    };
    let Some(api) = ffx::api(library) else { return refused("no FidelityFX runtime", ffx::ERROR) };
    let Some(mut backend) = ffx::backend() else { return refused("no host device", ffx::ERROR) };
    let version = title_version(desc);
    let mut version_desc = UpscaleVersion { header: Header::new(ffx::CREATE_UPSCALE_VERSION), version: version.unwrap_or(0) };
    let mut override_desc = std::env::var("LARP_FSR_VERSION")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .and_then(|want| {
            ffx::versions(library, ffx::CREATE_UPSCALE)
                .into_iter()
                .find(|(_, name)| name == &want || name.starts_with(&format!("{want}.")))
                .map(|(id, name)| {
                    tracing::info!(requested = %want, selected = %name, id = format_args!("{id:#x}"), "FSR: overriding upscaler version (LARP_FSR_VERSION)");
                    ffx::OverrideVersion {
                        header: Header::new(ffx::OVERRIDE_VERSION),
                        version_id: id,
                    }
                })
        });
    if version.is_some() {
        if let Some(ref mut ov) = override_desc {
            version_desc.header.next = &mut ov.header;
        }
        backend.header.next = &mut version_desc.header;
    } else if let Some(ref mut ov) = override_desc {
        backend.header.next = &mut ov.header;
    }
    let mut create = CreateUpscale {
        header: Header { kind: ffx::CREATE_UPSCALE, next: &mut backend.header },
        flags: if library == ffx::Library::Amd && without_auto_exposure() {
            title.flags & !AUTO_EXPOSURE
        } else {
            title.flags
        },
        max_render: title.max_render,
        max_upscale: title.max_upscale,
        message: Some(message as Message),
    };
    let mut context: ffx::Context = std::ptr::null_mut();
    // (What the context takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the upscaler's FidelityFX context is made");
    // SAFETY: the runtime's call with a chain of our descriptions, alive
    // for the call.
    let result = unsafe { (api.create)(&mut context, &mut create.header, std::ptr::null()) };
    memory("right after the upscaler's FidelityFX context is made");
    if result != ffx::OK || context.is_null() {
        return refused("the runtime refused it", result);
    }
    CREATED.fetch_add(1, Relaxed);
    let running = ffx::provider(library, &mut context);
    tracing::info!(
        flags = format_args!("{:#x}", create.flags),
        title_flags = format_args!("{:#x}", title.flags),
        auto_exposure = create.flags & AUTO_EXPOSURE != 0,
        pre_exposure = if library == ffx::Library::Amd {
            pre_exposure_override()
        } else {
            None
        },
        max_render = format_args!("{}x{}", title.max_render[0], title.max_render[1]),
        max_upscale = format_args!("{}x{}", title.max_upscale[0], title.max_upscale[1]),
        headers = version.map_or("none".to_owned(), |v| format!("{}.{}.{}", v >> 22, (v >> 12) & 0x3FF, v & 0xFFF)),
        runs = running.as_deref().unwrap_or("?"),
        "{name}: the title's upscaler context made"
    );
    *RUNNING[library as usize].lock().unwrap_or_else(|e| e.into_inner()) = running;
    (Context { runtime: Some(Arc::new(Runtime { library, context: Mutex::new(context) })) }, ffx::OK)
}

/// `ffxQuery` on an FSR context: the jitter phase count, jitter offset and
/// memory queries passed to the runtime on its context, with no chain (each
/// is a header, plain values and out pointers into the title's memory).
/// None: not passed (no runtime context, or another query), for
/// [`crate::dlss::query`] to answer.
pub(crate) fn query(ctx: &Context, desc: *mut u8) -> Option<u32> {
    let runtime = ctx.runtime.as_ref()?;
    let api = ffx::api(runtime.library)?;
    // SAFETY: the title's description, its header first.
    let kind = unsafe { desc.cast::<Header>().read_unaligned() }.kind;
    let size = match kind {
        ffx::QUERY_UPSCALE_JITTER_PHASE_COUNT => 0x20,
        ffx::QUERY_UPSCALE_JITTER_OFFSET => 0x28,
        ffx::QUERY_UPSCALE_GPU_MEMORY => 0x18,
        _ => return None,
    };
    let mut copy = [0u64; 5];
    // SAFETY: the title's description of `size` bytes, into ours of 40.
    unsafe { std::ptr::copy_nonoverlapping(desc.cast_const(), copy.as_mut_ptr().cast::<u8>(), size) };
    copy[1] = 0;
    let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the runtime's context and a description of the type it names.
    Some(unsafe { (api.query)(&mut *context, copy.as_mut_ptr().cast()) })
}

/// `FfxApiResourceState` bits as the legacy D3D12 states the runtime's
/// barriers give them (`ffxGetDX12StateFromResourceState`).
fn legacy_state(state: u32) -> u32 {
    const MAP: [(u32, u32); 9] = [
        (ffx::STATE_UNORDERED_ACCESS, 0x8),
        (ffx::STATE_COMPUTE_READ, 0x40),
        (1 << 3, 0x80),   // pixel read
        (1 << 4, 0x800),  // copy source
        (1 << 5, 0x400),  // copy destination
        (1 << 6, 0x200),  // indirect argument
        (1 << 8, 0x4),    // render target
        (1 << 9, 0x10),   // depth attachment
        (1 << 0, 0),      // common
    ];
    MAP.iter().filter(|(bit, _)| state & bit != 0).fold(0, |s, (_, legacy)| s | legacy)
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result,
            "upscaler (FidelityFX): a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// What the card's time in a dispatch of `library`'s upscaler goes under
/// (`crate::cardzones`).
pub(crate) fn card_name(library: ffx::Library) -> &'static str {
    match library {
        ffx::Library::Amd => "layer: FSR upscaling",
        ffx::Library::Ditto => "layer: DittoSR upscaling",
    }
}

/// `ffxDispatch` on an FSR context: the title's description recorded by the
/// runtime into the title's host list where the dispatch stands, with the
/// host list and host resources in place of the title's (each described as
/// the host texture is, the runtime's views being made of it), and the
/// layer's sharpening ([`crate::sharpen`]; the title asks none).
pub(crate) fn dispatch(ctx: &Context, ctx_flags: u32, desc: *const u8, title_list: This) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: FSR dispatch");
    // SAFETY: the title's description of this type.
    let title = unsafe { desc.cast::<DispatchUpscale>().read_unaligned() };
    let Some(runtime) = ctx.runtime.clone() else {
        SKIPPED.fetch_add(1, Relaxed);
        return ffx::ERROR;
    };
    let Some(api) = ffx::api(runtime.library) else { return ffx::ERROR };
    let mut code = ffx::ERROR;
    let mut ran = false;
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        // Time the dispatch as its own zone in the `LARP_CARD_TIMES` sums.
        crate::cardzones::own(list, "layer: upscaler (FSR)");
        let named = title.resources.map(|r| r.resource as This);
        // Each resource stated as the title states it, where that holds
        // the runtime's use; else moved for the dispatch (module comment).
        let needs = |i: usize| if i == OUTPUT { ffx::STATE_UNORDERED_ACCESS } else { ffx::STATE_COMPUTE_READ };
        let mut transitions = [(0, 0, 0); RESOURCE_COUNT];
        let mut count = 0;
        for (i, &resource) in named.iter().enumerate() {
            if !resource.is_null()
                && crate::resource::host_side(resource).is_some()
                && title.resources[i].state & needs(i) == 0
            {
                transitions[count] = (i, legacy_state(title.resources[i].state), legacy_state(needs(i)));
                count += 1;
            }
        }
        let moved = &transitions[..count];
        for &(i, from, to) in moved {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, from, to);
        }
        let host = std::array::from_fn(|i| match i {
            OUTPUT => crate::dlss::output_resource(list, named[i]),
            _ => crate::dlss::input_resource(list, named[i]),
        });
        let mut slots = [0; REQUIRED.len()];
        let missing = missing_slots(&host, &mut slots);
        let mut result = None;
        if missing.is_empty() {
            let mut d = title;
            d.header.next = std::ptr::null_mut();
            d.command_list = list.list.as_raw();
            for (i, resource) in d.resources.iter_mut().enumerate() {
                let stated = if moved.iter().any(|m| m.0 == i) { needs(i) } else { title.resources[i].state };
                *resource = match host[i] {
                    Some(h) => ffx::resource(h, stated),
                    None => ffx::Resource::NONE,
                };
            }
            crate::cardzones::own(list, card_name(runtime.library));
            let sharpness = crate::sharpen::strength();
            d.sharpen = u8::from(sharpness > 0.0);
            d.sharpness = sharpness;
            if runtime.library == ffx::Library::Amd {
                if let Some(pre_exposure) = pre_exposure_override() {
                    d.pre_exposure = pre_exposure;
                }
            }
            let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: the runtime's context, an open host list and live
            // host resources.
            result = Some(unsafe { (api.dispatch)(&mut *context, &d.header) });
        } else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    missing = ?missing,
                    "upscaler (FidelityFX): a dispatch recorded nothing; a resource the title named (by its place: colour 0, depth 1, \
                     motion vectors 2, output 6) has no host copy, and the output keeps what it had (said once; counted)"
                );
            }
        }
        samples::take(list, &title, &host, |i, copy| {
            let stated = if moved.iter().any(|m| m.0 == i) { needs(i) } else { title.resources[i].state };
            let (from, to) = (legacy_state(stated), 0x800);
            let (from, to) = if copy { (from, to) } else { (to, from) };
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, from, to);
        });
        for &(i, from, to) in moved {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, to, from);
        }
        let Some(result) = result else { return };
        // The runtime left the list in a state of its own.
        state.after_foreign(list);
        // The list's run needs the context: destroyed only after it.
        list.hold(Box::new(runtime.clone()));
        if result != ffx::OK {
            once_failed("dispatching", result);
            crate::cardzones::own(list, crate::cardzones::AFTER_UPSCALER);
            return;
        }
        EVALUATED.fetch_add(1, Relaxed);
        code = ffx::OK;
        // The frame's depth, motion vectors and camera, for the frame
        // generated at its present.
        crate::dlssfg::dispatched(
            list,
            title_list,
            &crate::dlssfg::Dispatched {
                depth: named[1],
                vectors: named[2],
                render: title.render,
                upscale: title.upscale,
                vectors_scale: title.vectors_scale,
                jitter: title.jitter,
                reset: title.reset != 0,
                planes: title.planes,
                fov: title.fov,
                depth_inverted: ctx_flags & DEPTH_INVERTED != 0,
                vectors_jittered: ctx_flags & MV_JITTERED != 0,
                vectors_at_output: ctx_flags & DISPLAY_RESOLUTION_MV != 0,
            },
        );
        crate::cardzones::own(list, crate::cardzones::AFTER_UPSCALER);
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
    }
    code
}

/// What the title hands the upscaler and what comes of it, saved to files (`LARP_UPSCALER_SAMPLES`: the
/// folder; unset, nothing): two frames one after the other, five times, 20 s of world apart. Whether the
/// motion vectors lead from a frame to the one before it is then a matter of checking, not of looks.
mod samples {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::{D3D12_PLACED_SUBRESOURCE_FOOTPRINT, ID3D12Resource};

    const TIMES: u32 = 5;
    /// Dispatches in the world between two samples (20 s at 30 frames a second).
    const APART: u32 = 600;
    /// Dispatches after which the card has run a copy.
    const LATER: u32 = 12;
    const NAMES: [&str; RESOURCE_COUNT] = ["colour", "depth", "motion", "exposure", "reactive", "transparency", "output"];

    struct Copy {
        due: u32,
        file: String,
        buffer: ID3D12Resource,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    }

    struct State {
        dispatches: u32,
        copies: Vec<Copy>,
    }

    static STATE: Mutex<State> = Mutex::new(State { dispatches: 0, copies: Vec::new() });

    fn folder() -> Option<&'static std::path::Path> {
        static FOLDER: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
        FOLDER
            .get_or_init(|| {
                let folder = std::path::PathBuf::from(std::env::var_os("LARP_UPSCALER_SAMPLES").filter(|f| !f.is_empty())?);
                std::fs::create_dir_all(&folder).ok()?;
                tracing::info!(folder = %folder.display(), "upscaler samples: {TIMES} times two frames are saved (LARP_UPSCALER_SAMPLES)");
                Some(folder)
            })
            .as_deref()
    }

    /// Which sample and which of its frames the `n`th dispatch in the world is.
    pub(super) fn which(n: u32) -> Option<(u32, u32)> {
        let (sample, frame) = (n / APART, n % APART);
        ((1..=TIMES).contains(&sample) && frame < 2).then_some((sample, frame))
    }

    /// `move_to` takes a resource's place to the state a copy reads it in (true), and back.
    pub(super) fn take(
        list: &crate::host::HostList,
        title: &DispatchUpscale,
        host: &[Option<&ID3D12Resource>; RESOURCE_COUNT],
        move_to: impl Fn(usize, bool),
    ) {
        let Some(folder) = folder() else { return };
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if crate::frame::in_world() || !state.copies.is_empty() {
            state.dispatches += 1;
        }
        let n = state.dispatches;
        let (due, wait) = std::mem::take(&mut state.copies).into_iter().partition(|c| c.due <= n);
        state.copies = wait;
        save(folder, due);
        let Some((sample, frame)) = which(n) else { return };
        let Some(device) = crate::host::host().map(|h| &h.device) else { return };
        let mut said = format!(
            "jitter {:?}\nvectors_scale {:?}\nrender {:?}\nupscale {:?}\nframe_ms {}\npre_exposure {}\nreset {}\nplanes {:?}\nfov {}\nmeters {}\nflags {:#x}\n",
            title.jitter,
            title.vectors_scale,
            title.render,
            title.upscale,
            title.frame_ms,
            title.pre_exposure,
            title.reset,
            title.planes,
            title.fov,
            title.meters,
            title.flags
        );
        for (i, resource) in host.iter().enumerate() {
            let Some(resource) = resource else { continue };
            move_to(i, true);
            let copied = crate::capture::read_back(device, &list.list, resource);
            move_to(i, false);
            let Some((buffer, footprint)) = copied else { continue };
            let f = footprint.Footprint;
            said += &format!("{} format {} {}x{} pitch {}\n", NAMES[i], f.Format.0, f.Width, f.Height, f.RowPitch);
            state.copies.push(Copy { due: n + LATER, file: format!("{sample}-{frame}-{}.raw", NAMES[i]), buffer, footprint });
        }
        let _ = std::fs::write(folder.join(format!("{sample}-{frame}.txt")), said);
    }

    fn save(folder: &'static std::path::Path, copies: Vec<Copy>) {
        for c in copies {
            let len = c.footprint.Footprint.RowPitch as usize * c.footprint.Footprint.Height as usize;
            let mut data = std::ptr::null_mut();
            // SAFETY: a read-back buffer of `len` bytes or more whose copy the card has run.
            let bytes = unsafe {
                if c.buffer.Map(0, None, Some(&mut data)).is_err() {
                    continue;
                }
                let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len).to_vec();
                c.buffer.Unmap(0, None);
                bytes
            };
            std::thread::spawn(move || std::fs::write(folder.join(c.file), bytes));
        }
    }
}

/// The FSR part of the upscaler's report line (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "FidelityFX (FSR, DittoSR) {:.2} dispatched, {:.2} failed, {:.2} with nothing recorded (no host list, resource or context); since \
         the start {} contexts made, {} destroyed, {} refused",
        per(&EVALUATED),
        per(&FAILED),
        per(&SKIPPED),
        CREATED.load(Relaxed),
        DESTROYED.load(Relaxed),
        REFUSED.load(Relaxed),
    )
}


#[cfg(test)]
mod tests {
    use super::{missing_slots, parse_pre_exposure, parse_without_auto_exposure, REQUIRED, RESOURCE_COUNT};

    #[test]
    fn missing_slots_report_only_absent_required_resources_in_dispatch_order() {
        let mut slots = [0; REQUIRED.len()];
        for mask in 0u8..128 {
            let host: [_; RESOURCE_COUNT] = std::array::from_fn(|i| (mask & (1 << i) != 0).then_some(()));
            let expected: Vec<_> = [0, 1, 2, 6].into_iter().filter(|&i| host[i].is_none()).collect();
            assert_eq!(missing_slots(&host, &mut slots), expected, "presence mask {mask:#09b}");
        }
    }

    #[test]
    fn samples_are_pairs_of_frames_five_times() {
        let taken: Vec<_> = (0..10_000).filter_map(|n| super::samples::which(n).map(|w| (n, w))).collect();
        assert_eq!(taken.len(), 10);
        assert_eq!((taken[0], taken[1], taken[9]), ((600, (1, 0)), (601, (1, 1)), (3001, (5, 1))));
    }

    #[test]
    fn auto_exposure_override_only_disables_explicitly() {
        assert!(!parse_without_auto_exposure(None));
        assert!(!parse_without_auto_exposure(Some("1")));
        assert!(!parse_without_auto_exposure(Some("on")));
        assert!(!parse_without_auto_exposure(Some(" true ")));
        assert!(parse_without_auto_exposure(Some("0")));
        assert!(parse_without_auto_exposure(Some(" off ")));
        assert!(parse_without_auto_exposure(Some("FALSE")));
        assert!(parse_without_auto_exposure(Some("no")));
    }

    #[test]
    fn pre_exposure_override_accepts_only_positive_finite_floats() {
        assert_eq!(parse_pre_exposure(None), None);
        assert_eq!(parse_pre_exposure(Some("0.25")), Some(0.25));
        assert_eq!(parse_pre_exposure(Some(" 1.0 ")), Some(1.0));
        assert_eq!(parse_pre_exposure(Some("0")), None);
        assert_eq!(parse_pre_exposure(Some("-0.25")), None);
        assert_eq!(parse_pre_exposure(Some("NaN")), None);
        assert_eq!(parse_pre_exposure(Some("inf")), None);
        assert_eq!(parse_pre_exposure(Some("invalid")), None);
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    const RENDER: [usize; 2] = [1280, 720];
    const OUT: [usize; 2] = [1920, 1080];

    fn noise(x: i32, y: i32) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        (h >> 8) as f32 / 16_777_216.0
    }

    /// The scene at a place of the output (pixels) in a frame: a road going by under a still car, one
    /// crack in five cells of 1.3 pixels unlit, and a beam that moves over both. The light, then whether
    /// the place is the car's, then the beam's part.
    fn scene(x: f32, y: f32, frame: f32, speed: [f32; 2]) -> (f32, bool, f32) {
        let beam_x = 500.0 + 9.0 * frame;
        let d = ((x - beam_x).powi(2) + (y - 300.0).powi(2)).sqrt();
        let beam = (1.0 - (d - 90.0) / 20.0).clamp(0.0, 1.0);
        if (700.0..1000.0).contains(&x) && (600.0..800.0).contains(&y) {
            return (0.02 + 0.03 * noise((x / 24.0) as i32, (y / 24.0) as i32), true, 0.0);
        }
        let (u, v) = (x + speed[0] * frame, y + speed[1] * frame);
        let lit = if noise((u / 1.3).floor() as i32, (v / 1.3).floor() as i32) < 0.2 { 0.03 } else { 0.3 };
        (lit * (0.4 + 0.6 * beam) * (0.8 + 0.4 * noise((u / 40.0).floor() as i32, (v / 40.0).floor() as i32)), false, beam)
    }

    /// Whether FSR costs less on the compute queue beside the next frame's draws than behind its own frame's
    /// on the one queue: frames of a load of small draws (`Scene::draw`) and one upscale each, all sent ahead
    /// and let go at once. Beside: frame n's upscale waits for its draws, frame n + 1's draws for nothing, and
    /// no more than one upscale is behind.
    #[test]
    #[ignore = "a measurement on the card; needs LARP_FSR_PATH"]
    fn fsr_beside_the_next_frames_draws() {
        let host = crate::host::host().expect("a device");
        ffx::prepare(ffx::Library::Amd).unwrap();
        let api = ffx::api(ffx::Library::Amd).unwrap();
        let device = &host.device;
        const FRAMES: usize = 12;
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            let kinds = [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE];
            let queues = kinds.map(|k| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: k, ..Default::default() }).unwrap());
            let fences = kinds.map(|_| device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE).unwrap());
            let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let texture = |size: [usize; 2], format, state| {
                let mut r: Option<ID3D12Resource> = None;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: size[0] as u64,
                    Height: size[1] as u32,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
                r.unwrap()
            };
            let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
            let inputs = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R16G16_FLOAT].map(|f| texture(RENDER, f, read));
            let output = texture(OUT, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let mut backend = ffx::backend().unwrap();
            let mut version = UpscaleVersion { header: Header::new(ffx::CREATE_UPSCALE_VERSION), version: 4 << 22 | 1 << 12 | 1 };
            let want = std::env::var("LARP_FSR_VERSION").unwrap_or_default();
            let id = ffx::versions(ffx::Library::Amd, ffx::CREATE_UPSCALE).into_iter().find(|v| !want.is_empty() && v.1.starts_with(&want));
            let mut pinned = ffx::OverrideVersion { header: Header::new(ffx::OVERRIDE_VERSION), version_id: id.as_ref().map_or(0, |v| v.0) };
            if id.is_some() {
                version.header.next = &mut pinned.header;
            }
            backend.header.next = &mut version.header;
            let mut create = CreateUpscale {
                header: Header { kind: ffx::CREATE_UPSCALE, next: &mut backend.header },
                flags: 0x29,
                max_render: RENDER.map(|v| v as u32),
                max_upscale: OUT.map(|v| v as u32),
                message: Some(message as Message),
            };
            let mut context: ffx::Context = std::ptr::null_mut();
            assert_eq!((api.create)(&mut context, &mut create.header, std::ptr::null()), ffx::OK);
            println!("FSR {}", ffx::provider(ffx::Library::Amd, &mut context).unwrap_or_default());
            let scene = crate::listbench::Scene::new(device);
            let mut first = true;
            let mut upscale = |l: &ID3D12GraphicsCommandList| {
                let r = |n: usize| ffx::resource(&inputs[n], ffx::STATE_COMPUTE_READ);
                let d = DispatchUpscale {
                    header: Header::new(ffx::DISPATCH_UPSCALE),
                    command_list: l.as_raw(),
                    resources: [r(0), r(1), r(2), ffx::Resource::NONE, ffx::Resource::NONE, ffx::Resource::NONE, ffx::resource(&output, ffx::STATE_UNORDERED_ACCESS)],
                    jitter: [0.1, -0.2],
                    vectors_scale: [1.0, 1.0],
                    render: RENDER.map(|v| v as u32),
                    upscale: OUT.map(|v| v as u32),
                    sharpen: 0,
                    sharpness: 0.0,
                    frame_ms: 16.7,
                    pre_exposure: 1.0,
                    reset: u8::from(std::mem::replace(&mut first, false)),
                    planes: [1000.0, 0.1],
                    fov: 0.9,
                    meters: 1.0,
                    flags: 0,
                };
                assert_eq!((api.dispatch)(&mut context, &d.header), ffx::OK);
            };
            let mut values = [0u64; 2];
            let mut opened = 0;
            // The milliseconds a frame of `draws` draws takes, with an upscale (`fsr`) and that beside (`beside`).
            let mut run = |draws: u32, fsr: bool, beside: bool| {
                let mut kept = Vec::new();
                opened += 1;
                for q in &queues {
                    q.Wait(&gate, opened).unwrap();
                }
                let start = values[1];
                for n in 0..FRAMES as u64 {
                    let list = |k: usize| {
                        let a: ID3D12CommandAllocator = device.CreateCommandAllocator(kinds[k]).unwrap();
                        let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, kinds[k], &a, None).unwrap();
                        (a, l)
                    };
                    let g = list(0);
                    if draws > 0 {
                        scene.draw(&g.1, true, 0, draws);
                    }
                    if fsr && !beside {
                        upscale(&g.1);
                    }
                    g.1.Close().unwrap();
                    if beside && n > 1 {
                        queues[0].Wait(&fences[1], start + n - 1).unwrap();
                    }
                    queues[0].ExecuteCommandLists(&[Some(g.1.cast().unwrap())]);
                    values[0] += 1;
                    queues[0].Signal(&fences[0], values[0]).unwrap();
                    kept.push(g);
                    if beside {
                        let c = list(1);
                        upscale(&c.1);
                        c.1.Close().unwrap();
                        queues[1].Wait(&fences[0], values[0]).unwrap();
                        queues[1].ExecuteCommandLists(&[Some(c.1.cast().unwrap())]);
                        values[1] += 1;
                        queues[1].Signal(&fences[1], values[1]).unwrap();
                        kept.push(c);
                    }
                }
                let began = std::time::Instant::now();
                gate.Signal(opened).unwrap();
                for k in 0..2 {
                    fences[k].SetEventOnCompletion(values[k], windows::Win32::Foundation::HANDLE::default()).unwrap();
                }
                device.GetDeviceRemovedReason().unwrap();
                began.elapsed().as_secs_f64() * 1e3 / FRAMES as f64
            };
            for (shown, draws) in [(1280, 45_000), (320, 60_000), (80, 60_000), (8, 60_000), (8, 120_000)] {
                crate::listbench::SHOWN.store(shown, std::sync::atomic::Ordering::Relaxed);
                let mut t = [const { Vec::new() }; 4];
                for _ in 0..3 {
                    for (k, (d, fsr, beside)) in [(draws, false, false), (0, true, false), (draws, true, false), (draws, true, true)].into_iter().enumerate() {
                        t[k].push(run(d, fsr, beside));
                    }
                }
                let [alone, fsr, behind, next] = t.map(|mut v| {
                    v.sort_by(f64::total_cmp);
                    v[v.len() / 2]
                });
                println!("{draws:6} draws over {shown:4} columns: alone {alone:6.2} ms, FSR alone {fsr:5.2}, one behind the other {behind:6.2}, FSR beside the next frame {next:6.2}: saves {:5.2} ms a frame", behind - next);
            }
            (api.destroy)(&mut context, std::ptr::null());
        }
    }

    /// What FSR as this process has it (`LARP_FSR_PATH`, and whatever DLL stands between; `LARP_FSR_VERSION`) makes of a
    /// known scene at the title's sizes: its error against the scene as it is, the grain left on the
    /// road, the car's trail, the beam's trail, and the card's time; each still and moving, without the
    /// title's masks and with them. `LARP_FSR_BENCH_OUT`: a folder the last pictures go to (raw f32).
    #[test]
    #[ignore = "a measurement on the card; needs LARP_FSR_PATH"]
    fn a_known_scene_through_fsr() {
        let host = crate::host::host().expect("a device");
        println!("{}", ffx::prepare(ffx::Library::Amd).unwrap());
        let api = ffx::api(ffx::Library::Amd).unwrap();
        let device = &host.device;
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let ticks = queue.GetTimestampFrequency().unwrap() as f64;
            let buffer = |kind, size: usize, state| {
                let mut r: Option<ID3D12Resource> = None;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: size as u64,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
                r.unwrap()
            };
            let texture = |size: [usize; 2], format, state| {
                let mut r: Option<ID3D12Resource> = None;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: size[0] as u64,
                    Height: size[1] as u32,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
                r.unwrap()
            };
            const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
            const WRITE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
            // Colour, depth, motion, mask: (texture, bytes a pixel, upload).
            let inputs: Vec<(ID3D12Resource, usize, ID3D12Resource)> = [
                (DXGI_FORMAT_R32G32B32A32_FLOAT, 16),
                (DXGI_FORMAT_R32_FLOAT, 4),
                (DXGI_FORMAT_R32G32_FLOAT, 8),
                (DXGI_FORMAT_R8_UNORM, 1),
            ]
            .map(|(format, size)| {
                let pitch = (RENDER[0] * size).next_multiple_of(256);
                (texture(RENDER, format, READ), size, buffer(D3D12_HEAP_TYPE_UPLOAD, pitch * RENDER[1], D3D12_RESOURCE_STATE_GENERIC_READ))
            })
            .into();
            let formats = [DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R8_UNORM];
            let map = |b: &ID3D12Resource| {
                let mut at = std::ptr::null_mut();
                b.Map(0, None, Some(&mut at)).unwrap();
                at.cast::<u8>()
            };
            let ups: Vec<*mut u8> = inputs.iter().map(|i| map(&i.2)).collect();
            let output = texture(OUT, DXGI_FORMAT_R32G32B32A32_FLOAT, WRITE);
            let out_pitch = (OUT[0] * 16).next_multiple_of(256);
            let back = buffer(D3D12_HEAP_TYPE_READBACK, out_pitch * OUT[1] + 64, D3D12_RESOURCE_STATE_COPY_DEST);
            let back_at = map(&back);
            let mut heap: Option<ID3D12QueryHeap> = None;
            device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap)
                .unwrap();
            let heap = heap.unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut turn = 0;
            let barrier = |r: &ID3D12Resource, from, to| D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        pResource: std::mem::transmute_copy(r),
                        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                        StateBefore: from,
                        StateAfter: to,
                    }),
                },
                ..Default::default()
            };
            let place = |b: &ID3D12Resource, format, size: [usize; 2], pitch: usize| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(b),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: format,
                            Width: size[0] as u32,
                            Height: size[1] as u32,
                            Depth: 1,
                            RowPitch: pitch as u32,
                        },
                    },
                },
            };
            let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(r),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            const FRAMES: usize = 40;
            let number = |name: &str| std::env::var(name).ok().and_then(|v| v.trim().parse::<f32>().ok());
            let dots = number("LARP_FSR_BENCH_DOTS");
            let scale = number("LARP_FSR_BENCH_SCALE").unwrap_or(1.0);
            for (name, speed) in [("still", [0.0, 0.0]), ("slow", [1.3, 0.7]), ("fast", [9.7, 5.2f32])] {
                for masks in [false, true] {
                    let mut backend = ffx::backend().unwrap();
                    let mut version = UpscaleVersion { header: Header::new(ffx::CREATE_UPSCALE_VERSION), version: 4 << 22 | 1 << 12 | 1 };
                    let want = std::env::var("LARP_FSR_VERSION").unwrap_or_default();
                    let id = ffx::versions(ffx::Library::Amd, ffx::CREATE_UPSCALE).into_iter().find(|v| !want.is_empty() && v.1.starts_with(&want));
                    let mut pinned = ffx::OverrideVersion { header: Header::new(ffx::OVERRIDE_VERSION), version_id: id.as_ref().map_or(0, |v| v.0) };
                    if id.is_some() {
                        version.header.next = &mut pinned.header;
                    }
                    backend.header.next = &mut version.header;
                    let mut create = CreateUpscale {
                        header: Header { kind: ffx::CREATE_UPSCALE, next: &mut backend.header },
                        flags: 0x29,
                        max_render: RENDER.map(|v| v as u32),
                        max_upscale: OUT.map(|v| v as u32),
                        message: Some(message as Message),
                    };
                    let mut context: ffx::Context = std::ptr::null_mut();
                    assert_eq!((api.create)(&mut context, &mut create.header, std::ptr::null()), ffx::OK);
                    let runs = ffx::provider(ffx::Library::Amd, &mut context).unwrap_or_default();
                    let mut ms = Vec::new();
                    for frame in 0..FRAMES {
                        let halton = |base: usize| {
                            let (mut f, mut r, mut i) = (1.0f32, 0.0, frame % 18 + 1);
                            while i > 0 {
                                f /= base as f32;
                                r += f * (i % base) as f32;
                                i /= base;
                            }
                            r - 0.5
                        };
                        let jitter = [halton(2), halton(3)];
                        for j in 0..RENDER[1] {
                            for i in 0..RENDER[0] {
                                let (x, y) = ((i as f32 + 0.5 - jitter[0]) * 1.5, (j as f32 + 0.5 - jitter[1]) * 1.5);
                                let (light, car, beam) = scene(x, y, frame as f32, speed);
                                // `LARP_FSR_BENCH_DOTS`: this part of the road's pixels is unlit in each frame,
                                // others in each (the title's lamp shadows are such noise by design); the road
                                // itself is even then.
                                let light = match dots {
                                    Some(part) if !car => {
                                        0.3 * if noise((i + frame * 7919) as i32, (j + frame * 104_729) as i32) < part { 0.12 } else { 1.0 }
                                    }
                                    _ => light,
                                } * scale;
                                let put = |n: usize, v: &[u8]| {
                                    let pitch = (RENDER[0] * inputs[n].1).next_multiple_of(256);
                                    std::ptr::copy_nonoverlapping(v.as_ptr(), ups[n].add(j * pitch + i * inputs[n].1), v.len());
                                };
                                let floats = |v: [f32; 4]| std::mem::transmute::<[f32; 4], [u8; 16]>(v);
                                put(0, &floats([light, light, light, 1.0]));
                                put(1, &if car { 0.02f32 } else { 0.01 }.to_le_bytes());
                                let motion = if car { [0.0; 2] } else { speed.map(|s| s / 1.5) };
                                put(2, &floats([motion[0], motion[1], 0.0, 0.0])[..8]);
                                put(3, &[if beam > 0.0 && beam < 1.0 { 200 } else { 0 }]);
                            }
                        }
                        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                        let list: ID3D12GraphicsCommandList =
                            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                        for (n, (t, size, up)) in inputs.iter().enumerate() {
                            list.ResourceBarrier(&[barrier(t, READ, D3D12_RESOURCE_STATE_COPY_DEST)]);
                            let pitch = (RENDER[0] * size).next_multiple_of(256);
                            list.CopyTextureRegion(&whole(t), 0, 0, 0, &place(up, formats[n], RENDER, pitch), None);
                            list.ResourceBarrier(&[barrier(t, D3D12_RESOURCE_STATE_COPY_DEST, READ)]);
                        }
                        let read = |n: usize| ffx::resource(&inputs[n].0, ffx::STATE_COMPUTE_READ);
                        let mask = if masks { read(3) } else { ffx::Resource::NONE };
                        let d = DispatchUpscale {
                            header: Header::new(ffx::DISPATCH_UPSCALE),
                            command_list: list.as_raw(),
                            resources: [read(0), read(1), read(2), ffx::Resource::NONE, mask, mask, ffx::resource(&output, ffx::STATE_UNORDERED_ACCESS)],
                            jitter,
                            vectors_scale: [1.0, 1.0],
                            render: RENDER.map(|v| v as u32),
                            upscale: OUT.map(|v| v as u32),
                            sharpen: 0,
                            sharpness: 0.0,
                            frame_ms: 33.3,
                            pre_exposure: 1.0,
                            reset: u8::from(frame == 0),
                            planes: [1000.0, 0.1],
                            fov: 0.9,
                            meters: number("LARP_FSR_BENCH_METERS").unwrap_or(1.0),
                            flags: 0,
                        };
                        list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        assert_eq!((api.dispatch)(&mut context, &d.header), ffx::OK);
                        list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        list.ResourceBarrier(&[barrier(&output, WRITE, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                        list.CopyTextureRegion(&place(&back, formats[0], OUT, out_pitch), 0, 0, 0, &whole(&output), None);
                        list.ResourceBarrier(&[barrier(&output, D3D12_RESOURCE_STATE_COPY_SOURCE, WRITE)]);
                        list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, (out_pitch * OUT[1]) as u64);
                        list.Close().unwrap();
                        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                        turn += 1;
                        queue.Signal(&fence, turn).unwrap();
                        fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                        device.GetDeviceRemovedReason().unwrap();
                        let t = back_at.add(out_pitch * OUT[1]).cast::<[u64; 2]>().read_unaligned();
                        ms.push((t[1] - t[0]) as f64 / ticks * 1e3);
                    }
                    ms.sort_by(f64::total_cmp);
                    let got = |x: usize, y: usize| back_at.add(y * out_pitch + x * 16).cast::<f32>().read_unaligned();
                    let last = (FRAMES - 1) as f32;
                    let truth = |x: usize, y: usize| {
                        (0..16)
                            .map(|k| scene(x as f32 + (k % 4) as f32 * 0.25 + 0.125, y as f32 + (k / 4) as f32 * 0.25 + 0.125, last, speed).0)
                            .sum::<f32>()
                            / 16.0
                    };
                    // Error and mean over a box, as parts of what is there.
                    let measure = |x0: usize, x1: usize, y0: usize, y1: usize| {
                        let (mut e, mut m, mut t2, mut g2, mut tm, mut gm, mut n) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
                        for y in y0..y1 {
                            for x in x0..x1 {
                                let (g, t) = (f64::from(got(x, y)), f64::from(truth(x, y)));
                                e += (g - t).powi(2);
                                m += g - t;
                                t2 += t * t;
                                g2 += g * g;
                                tm += t;
                                gm += g;
                                n += 1.0;
                            }
                        }
                        let mean = tm / n;
                        let spread = |s: f64, a: f64| (s / n - (a / n).powi(2)).max(0.0).sqrt();
                        [(e / n).sqrt() / mean, m / n / mean, spread(t2, tm) / mean, spread(g2, gm) / mean]
                    };
                    if dots.is_some() {
                        // How even the road came out: its spread, and the part of it under 0.7 of its mean.
                        let road: Vec<f32> = (700..1000).flat_map(|y| (1300..1700).map(move |x| (x, y))).map(|(x, y)| got(x, y)).collect();
                        let mean = road.iter().sum::<f32>() / road.len() as f32;
                        let spread = (road.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / road.len() as f32).sqrt() / mean;
                        let dark = road.iter().filter(|&&v| v < 0.7 * mean).count() as f32 / road.len() as f32;
                        println!("{runs} {name} masks {masks}: road mean {:.3} of 0.3, spread {spread:.4}, dark dots {:.2}%", mean / scale, dark * 100.0);
                        (api.destroy)(&mut context, std::ptr::null());
                        continue;
                    }
                    let front = 500 + 9 * (FRAMES - 1);
                    println!(
                        "{runs} {name} masks {masks}: road error, bias, contrast there, contrast made {:.3?}; behind the car {:.3?}; \
                         behind the beam {:.3?}; ms median {:.2} most {:.2}",
                        measure(1300, 1700, 700, 1000),
                        measure(670, 700, 610, 790),
                        measure(front - 160, front - 112, 290, 310),
                        ms[ms.len() / 2],
                        ms[ms.len() - 1],
                    );
                    if let Some(out) = std::env::var_os("LARP_FSR_BENCH_OUT") {
                        let bytes = std::slice::from_raw_parts(back_at, out_pitch * OUT[1]);
                        std::fs::write(std::path::Path::new(&out).join(format!("{name}{}.raw", u8::from(masks))), bytes).unwrap();
                    }
                    (api.destroy)(&mut context, std::ptr::null());
                }
            }
        }
    }
}
