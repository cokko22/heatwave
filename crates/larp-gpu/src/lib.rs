//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

mod submitzones;
pub mod framewaits;
#[cfg(feature = "aftermath")]
mod aftermath;
mod addressmap;
mod allocators;
mod askwhy;
mod cullfirst;
mod paging;
mod submitahead;
mod texheap;
mod barriers;
mod beside;
mod byteviews;
mod pix;
mod made;
mod heaps;
mod heldsets;
#[cfg(test)]
mod clearbench;
#[cfg(all(test, target_arch = "x86_64"))]
mod feedbench;
#[cfg(test)]
mod listbench;
#[cfg(test)]
mod packbench;
#[cfg(test)]
mod targetbench;
mod slow;
mod sparse;
mod brightness;
mod cardpace;
mod clockkeeper;
mod overlapprobe;
mod drivername;
pub mod cardmem;
mod hostmem;
mod depthslots;
mod spreadlock;
mod poolheap;
mod heapdirect;
mod querypool;
pub mod heapfeed;
/// What ends the host's render passes, counted.
#[cfg(feature = "diagnostics")]
mod passes;
pub mod pager;
pub mod pieces;
/// Streamed mip levels on the card, under handles (in the title's memory's place).
pub mod mips;
mod bufobj;
/// The title's freed view slots, held back from its pool while lists in flight can name them.
pub mod slotfree;
/// Diagnostics: what each host descriptor shows, and those that show a destroyed object.
mod shows;
/// Diagnostics: the slots a material's texture-index table names, by what each names.
#[cfg(feature = "diagnostics")]
pub mod tableslots;
pub mod bvh;
pub mod dlss;
pub mod dlssfg;
/// The programs of the title's depth of field, listed; nothing acts on them yet.
pub mod dof;
pub mod mfg;
pub mod slfg;
pub mod ffx;
pub mod fsr;
mod fsrfg;
mod mvfg;
pub mod capture;
pub mod console;
pub mod antilag;
pub mod copyback;
#[cfg(feature = "diagnostics")]
mod constcheck;
#[cfg(feature = "diagnostics")]
pub mod passrec;
#[cfg(feature = "diagnostics")]
mod copystat;
pub mod descriptor;
mod detile_gpu;
pub mod device;
mod draw;
mod perf_flags;
pub use perf_flags::opt_fence_wait;
pub mod dxgi;
pub mod fence;
pub mod frame;
mod finals;
pub mod cardzones;
mod fillclose;
mod formatviews;
mod hairtables;
mod halves;
pub mod hdr;
pub(crate) mod hudless;
mod host;
pub mod nvapi;
mod indirect;
mod joinsends;
pub mod list;
mod loopreport;
pub mod object;
pub mod overlay;
mod truepresents;
mod output_mode;
pub mod pipeline;
mod primitive;
pub mod query;
pub mod queue;
mod queues;
pub mod reflex;
pub(crate) mod recordtimes;
pub mod regions;
pub mod resource;
pub mod root;
pub mod rootsize;
mod rt;
mod sampler;
pub mod shader_cache;
pub mod shader_replace;
pub mod sharpen;
mod memory;
mod shadow;
mod safecopy;
mod staging;
#[cfg(feature = "diagnostics")]
mod nullviews;
#[cfg(feature = "diagnostics")]
mod skinstat;
pub mod signature;
pub mod texevents;
#[cfg(feature = "diagnostics")]
mod pickwatch;
#[cfg(feature = "diagnostics")]
mod texlevels;
mod tdr;
mod texture;
mod titleviews;
mod hitch;
mod turns;
pub mod planes;
mod stall;
pub mod streamed;
pub mod tablefill;
mod vmcalls;
mod watch;
pub mod wcheap;
pub mod whereat;
pub mod wcdemand;
mod work_queue;
#[cfg(feature = "diagnostics")]
mod writers;

pub use host::{alt_enter, on_alt_enter, on_every_report, on_failure, on_frame_thread, on_list_thread, on_report, on_title_frame_thread, set_borderless};
pub use output_mode::{set_default_present_cap, set_present_size};
pub use hostmem::title_wc_heap;
pub use titleviews::title_memory_view;
/// For the runtime's changes of mapping (`larp-hle` xmem): `f`, a call
/// that maps (`unmap` false) or takes away (true) a view of title memory,
/// timed with our own memory-map calls in diagnostics builds.
pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        larp_tracy::zone!("title memory: unmap a view")
    } else {
        larp_tracy::zone!("title memory: map a view")
    };
    vmcalls::timed(f, |_| if unmap { vmcalls::Vm::Unmap } else { vmcalls::Vm::Map })
}
/// The runtime's memory-map calls other than mapping a view into a
/// placeholder and taking one away ([`mapping_call`]).
#[derive(Clone, Copy)]
pub enum MappingCall {
    /// Splitting a placeholder around a range before mapping a view there,
    /// or joining the placeholders a range lies over.
    Split,
}
/// For the runtime's other memory-map calls: `f`, a call of kind `kind`,
/// timed with our own memory-map calls in diagnostics builds; `ok` says
/// whether it did what it was asked (a split that failed is counted apart).
pub fn mapping_call_of<T>(kind: MappingCall, f: impl FnOnce() -> T, ok: impl FnOnce(&T) -> bool) -> T {
    let _zone = match kind {
        MappingCall::Split => larp_tracy::zone!("title memory: split a placeholder"),
    };
    vmcalls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => vmcalls::Vm::Split,
        MappingCall::Split => vmcalls::Vm::SplitFailed,
    })
}
/// Diagnostics, for the runtime's changes of mapping: counts `n` under
/// `what` (0 scattered mappings, 1 their pages, 2 their runs of addresses
/// that follow one another, 3 pages mapped where they are shown already,
/// 4 placeholder splits not made as the range was known to be one
/// placeholder, 5 of those mappings failing all the same).
pub fn mapping_note(what: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_note(what, n);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, n);
}
/// Where a change of title memory's mapping comes from ([`mapping_change`]).
#[derive(Clone, Copy)]
pub enum MappingOrigin {
    /// `XMemMapPhysicalPages` called by `XMemMapPhysicalPagesScatter`, page
    /// by page.
    Scatter,
    /// `XMemMapPhysicalPages` called by the title, returning to `at`; the
    /// title's image is at `image` (0 unknown).
    Title { at: usize, image: usize },
}
/// Diagnostics: one change of title memory's mapping from `origin`, mapping
/// (`map`) or clearing `pages` pages.
pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_change(origin, map, pages);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (origin, map, pages);
}
pub use watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping,
    title_memory_view_again, title_memory_view_call, title_memory_view_cut, title_memory_view_short,
};

pub mod hud_layout;

mod driverthreads;
pub use driverthreads::set_driver_thread_cpus;
pub mod xeunlock;

/// The tests' program asks for the D3D12 in `D3D12` folder beside it, as `larp.exe` does (`agility.rs`): Windows 10's
/// own is too old for the tests that need a device. Without that folder they get Windows' own.
#[cfg(test)]
mod agility_for_tests {
    #[repr(transparent)]
    pub struct Path(*const u8);
    // SAFETY: it points to a constant.
    unsafe impl Sync for Path {}
    #[unsafe(no_mangle)]
    #[used]
    pub static D3D12SDKVersion: u32 = 620;
    #[unsafe(no_mangle)]
    #[used]
    pub static D3D12SDKPath: Path = Path(c".\\D3D12\\".as_ptr().cast());
    #[unsafe(link_section = ".drectve")]
    #[used]
    static EXPORTS: [u8; 57] = *b" /EXPORT:D3D12SDKVersion,DATA /EXPORT:D3D12SDKPath,DATA  ";
}
