// Ported from the author's own panels for VIctory and Darner (their `hud.rs`): the palette.
//! What a painted panel is drawn from: the figures of the moment ([`Snapshot`]) and the palette.

/// The figures a painted panel is drawn from, taken every half second.
#[derive(Clone)]
pub(super) struct Snapshot {
    /// The title's frame rate, its frame time and the 1 % low's rate.
    pub(super) fps: f64,
    pub(super) frame_ms: f64,
    pub(super) low1_fps: f64,
    /// The 0.1 % low's rate.
    pub(super) low01_fps: f64,
    /// The last minute: its mean rate and its longest frame.
    pub(super) avg_fps: f64,
    pub(super) worst_ms: f64,
    /// Frame time percentiles (ms) from the last minute: p50, p95, p99.
    pub(super) p50_ms: f64,
    pub(super) p95_ms: f64,
    pub(super) p99_ms: f64,
    /// Total swap chain presents so far (for `FRAME xxxxxx` footer).
    pub(super) frame_count: u64,
    /// The last [`super::LINE_MS`] of frames' times (ms), oldest first, for the frame-time graph.
    pub(super) times: Vec<f32>,
    /// Frame generation: frames shown for each of the title's (0: off), and whether it is AMD's.
    pub(super) generation: (u32, bool),
    /// The frames a second the screen shows (generated ones included).
    pub(super) screen_fps: f64,
    /// Whether any frame counts yet (until then the figures show "--").
    pub(super) counted: bool,
    pub(super) height: u32,
    /// The size it is painted at.
    pub(super) size: super::super::perf::Size,
    /// The PC's figures, for the full panel (the painting thread fills them in).
    pub(super) vitals: Vitals,
}

/// How busy the PC is and what its memories hold (none: not known, shown as "--").
#[derive(Clone, Default)]
pub(super) struct Vitals {
    /// The card's and the processor's names, the upscaler, the size shown and the size rendered.
    pub(super) gpu_name: String,
    pub(super) cpu_name: String,
    pub(super) upscaler: String,
    pub(super) output: (u32, u32),
    pub(super) render: Option<(u32, u32)>,
    /// The upscaler's mode (none: the game's own upscaler).
    pub(super) quality: Option<&'static str>,
    /// Percent.
    pub(super) gpu: Option<f32>,
    pub(super) cpu: Option<f32>,
    /// The card's temperature (degrees Celsius), clock (MHz) and power (W).
    pub(super) gpu_temp: Option<i32>,
    pub(super) gpu_clock: Option<i32>,
    pub(super) gpu_power: Option<i32>,
    /// This program's share of the processor, percent, and its bytes of the PC's memory.
    pub(super) cpu_own: Option<f32>,
    pub(super) ram_own: Option<u64>,
    /// Pipelines (shaders) being made or waiting for it.
    pub(super) compiling: u64,
    /// Bytes in use, and of how many: the card's (this program's use, of what Windows lets it have)
    /// and the PC's (every program's).
    pub(super) vram: Option<(u64, u64)>,
    pub(super) ram: Option<(u64, u64)>,
    /// Real GPU memory breakdown from `crate::hostmem::now()` (Card place).
    /// `[images, title, host, streamed_tex, rt_bvh, render_targets, buffers, other, device_total]`
    pub(super) vram_pools: [u64; 9],
    /// Whether ray tracing allocation is active.
    pub(super) rt_on: bool,
    /// Build hash shown in `DISPLAY`.
    pub(super) build: String,
    /// Number of logical CPU cores (for multi-core `Process` % in Ultra).
    pub(super) cpu_cores: u32,
    /// Top 3 threads `(tid, pct)` sampled only in Ultra.
    pub(super) top_threads: Vec<(u32, f32)>,
}

// Heatwave's palette (sRGB 0..255), on its dark ground (`panels::COLOURS`).
/// The figures.
pub(super) const TEXT: [u8; 3] = [238, 241, 244];
/// The labels.
pub(super) const LABEL: [u8; 3] = [150, 159, 172];
/// Mint cream: the frame rate and the line of frame times.
pub(super) const MINT: [u8; 3] = [226, 249, 201];
/// Leaf green: the bars, and frame generation's rate.
pub(super) const LEAF: [u8; 3] = [78, 184, 55];
/// A figure at its limit (the one colour not of the palette, so that it is seen).
pub(super) const LIMIT: [u8; 3] = [255, 176, 64];
