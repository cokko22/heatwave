//! Distinct WingVIn-style performance overlays for the four detailed levels:
//! - `paint_fps`          (`FPS`):          header + FPS / ms / lows + CPU & GPU bars
//! - `paint_frame_timing` (`Frame Timing`): + frametime graph (33.3/16.7 ref), P50/P95/P99/MAX, CARD, footer
//! - `paint_full`         (`Full`):         + DISPLAY (Output, Render, Upscaler, Ray tracing, Ray regen, Build),
//!                                            MEMORY (VRAM resident, Tracked allocations 2x2 grid, Process RSS), footer
//! - `paint_ultra`        (`Ultra`):        + MEMORY (VRAM resident, Process RSS),
//!                                            UPSCALING (preset, active, FG configured, FG active, Generated frames),
//!                                            VRAM ALLOCATED (Device heap bar + Accel structs, Textures, Render targets, Buffers, Other),
//!                                            CPU (Process % + top 3 threads), footer

use super::super::panels;
use super::canvas::{Align, Canvas};
use super::paint::{LABEL, LEAF, LIMIT, Snapshot, TEXT};

const WIDTH: f32 = 340.0;
const PAD: f32 = 14.0;

const GPU_BAR: [u8; 3] = [230, 57, 92];       // rose red
const CPU_BAR: [u8; 3] = [140, 150, 168];     // cool slate
const CARD_BAR: [u8; 3] = [244, 178, 60];     // amber
const VRAM_BAR: [u8; 3] = [230, 57, 92];      // rose red
const HEAP_IMAGES: [u8; 3] = [230, 57, 92];   // red
const HEAP_TITLE: [u8; 3] = [66, 214, 128];   // green
const HEAP_HOST: [u8; 3] = [150, 159, 172];   // slate
const HEAP_TEX: [u8; 3] = [244, 178, 60];     // amber
const DIM: [u8; 3] = [138, 146, 160];

fn gib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

fn graph_heights(times: &[f32], points: usize, top_ms: f32) -> Vec<f32> {
    if times.is_empty() || points == 0 {
        return Vec::new();
    }
    let points = points.min(times.len());
    (0..points)
        .map(|i| {
            times[i * times.len() / points..(i + 1) * times.len() / points]
                .iter()
                .copied()
                .fold(0.0, f32::max)
                / top_ms.max(1.0)
        })
        .collect()
}

fn est_cpu_gpu_ms(s: &Snapshot) -> (f64, f64) {
    let fm = s.frame_ms.max(0.0);
    let gpu_pct = s.vitals.gpu.unwrap_or(80.0).clamp(5.0, 100.0) as f64 / 100.0;
    let cpu_pct = s.vitals.cpu_own.or(s.vitals.cpu).unwrap_or(35.0).clamp(5.0, 100.0) as f64 / 100.0;
    let gpu_ms = (fm * gpu_pct * 0.92).min(fm);
    let cpu_ms = (fm * (cpu_pct * 0.65).min(0.85)).min(fm);
    (cpu_ms, gpu_ms)
}

fn draw_bar_row(c: &mut Canvas, left: f32, right: f32, y: f32, k: f32, label: &str, pct: f32, color: [u8; 3], val: &str, label_w: f32, val_w: f32) {
    c.text(left, y * k, 11.5 * k, 400, LABEL, 1.0, Align::Left, label);
    let bx = left + label_w * k;
    let bw = (right - val_w * k - bx).max(36.0 * k);
    let bh = (4.5 * k).max(3.0);
    let by = (y + 6.5) * k;
    c.bar(bx, by, bw, bh, TEXT, 0.14);
    c.bar(bx, by, bw * pct.clamp(0.0, 1.0), bh, color, 1.0);
    c.text(right, y * k, 11.5 * k, 500, TEXT, 1.0, Align::Right, val);
}

fn draw_kv(c: &mut Canvas, left: f32, right: f32, y: f32, k: f32, label: &str, value: &str, extra: Option<&str>, val_col: [u8; 3]) {
    c.text(left, y * k, 11.5 * k, 400, LABEL, 1.0, Align::Left, label);
    if let Some(ex) = extra {
        let mid = left + (right - left) * 0.36;
        c.text(mid, y * k, 11.5 * k, 600, val_col, 1.0, Align::Left, value);
        c.text(right, y * k, 11.0 * k, 400, LABEL, 1.0, Align::Right, ex);
    } else {
        c.text(right, y * k, 11.5 * k, 600, val_col, 1.0, Align::Right, value);
    }
}

fn draw_section_head(c: &mut Canvas, left: f32, y: f32, k: f32, title: &str) {
    c.text(left, y * k, 10.0 * k, 600, DIM, 1.0, Align::Left, title);
}

fn draw_header_and_cpu_gpu(c: &mut Canvas, s: &Snapshot, left: f32, right: f32, k: f32) -> f32 {
    let accent = panels::accent_rgb();
    let ver = env!("CARGO_PKG_VERSION");
    c.text(left, (PAD - 3.0) * k, 10.5 * k, 400, DIM, 1.0, Align::Left, &format!("Heatwave {ver}"));

    let y_fps = PAD + 10.0;
    let rate_w = c.text(left - 1.0 * k, y_fps * k, 36.0 * k, 400, TEXT, 1.0, Align::Left, &format!("{:.0}", s.fps));
    c.text(left + rate_w + 4.0 * k, (y_fps + 20.0) * k, 10.5 * k, 500, LABEL, 1.0, Align::Left, "FPS");
    if s.generation.0 > 1 {
        c.text(left + rate_w + 4.0 * k, (y_fps + 5.0) * k, 11.5 * k, 600, LEAF, 1.0, Align::Left, &format!("{:.0}", s.screen_fps));
    }

    c.text(right, (y_fps + 2.0) * k, 14.5 * k, 500, TEXT, 1.0, Align::Right, &format!("{:.1} ms", s.frame_ms));
    let lows = if s.counted {
        format!("1%  {:.1}  |  0.1%  {:.1} FPS", s.low1_fps, s.low01_fps)
    } else {
        "1%  \u{2013}  |  0.1%  \u{2013} FPS".to_owned()
    };
    c.text(right, (y_fps + 22.0) * k, 10.5 * k, 400, LABEL, 1.0, Align::Right, &lows);

    let (cpu_ms, gpu_ms) = est_cpu_gpu_ms(s);
    let max_ms = s.frame_ms.max(16.7) as f32;
    let mut y = y_fps + 44.0;
    draw_bar_row(c, left, right, y, k, "CPU", (cpu_ms as f32 / max_ms).clamp(0.02, 1.0), CPU_BAR, &format!("{cpu_ms:.1} ms"), 56.0, 58.0);
    y += 17.0;
    draw_bar_row(c, left, right, y, k, "GPU", (gpu_ms as f32 / max_ms).clamp(0.02, 1.0), if gpu_ms > 16.7 { GPU_BAR } else { accent }, &format!("{gpu_ms:.1} ms"), 56.0, 58.0);
    y + 19.0
}

fn draw_frame_timing_block(c: &mut Canvas, s: &Snapshot, left: f32, right: f32, mut y: f32, k: f32) -> f32 {
    let g_h = 36.0;
    let label_room = 34.0 * k;
    let gw = (right - left - label_room).max(60.0 * k);
    let top_ms = s.times.iter().copied().fold(40.0_f32, f32::max).max(40.0) * 1.1;

    // Reference lines: 33.3 ms (30 FPS) and 16.7 ms (60 FPS)
    let y33 = y + g_h * (1.0 - (33.3 / top_ms).clamp(0.0, 1.0));
    let y16 = y + g_h * (1.0 - (16.7 / top_ms).clamp(0.0, 1.0));
    c.bar(left, y33 * k, gw, (1.0 * k).max(1.0), DIM, 0.25);
    c.bar(left, y16 * k, gw, (1.0 * k).max(1.0), DIM, 0.25);
    c.text(right, (y33 - 6.0) * k, 10.0 * k, 400, DIM, 1.0, Align::Right, "33.3");
    c.text(right, (y16 - 6.0) * k, 10.0 * k, 400, DIM, 1.0, Align::Right, "16.7");

    let pts = graph_heights(&s.times, 96, top_ms);
    c.line((left, y * k, gw, g_h * k), &pts, (1.5 * k).max(1.3), GPU_BAR);
    y += g_h + 9.0;

    // Percentiles row: P50 / P95 / P99 / MAX
    let w4 = (right - left) / 4.0;
    let items = if s.counted {
        [
            ("P50", format!("{:.1}", s.p50_ms)),
            ("P95", format!("{:.1}", s.p95_ms)),
            ("P99", format!("{:.1}", s.p99_ms)),
            ("MAX", format!("{:.1}", s.worst_ms)),
        ]
    } else {
        [
            ("P50", "\u{2013}".to_owned()),
            ("P95", "\u{2013}".to_owned()),
            ("P99", "\u{2013}".to_owned()),
            ("MAX", "\u{2013}".to_owned()),
        ]
    };
    for (i, (lbl, val)) in items.iter().enumerate() {
        let x = left + w4 * i as f32;
        let lw = c.text(x, y * k, 10.0 * k, 400, DIM, 1.0, Align::Left, lbl);
        c.text(x + lw + 3.5 * k, y * k, 10.8 * k, 600, TEXT, 1.0, Align::Left, val);
    }
    y += 20.0;

    // CARD section
    draw_section_head(c, left, y, k, "CARD");
    y += 15.0;
    let busy = s.vitals.gpu.unwrap_or(0.0);
    draw_bar_row(c, left, right, y, k, "Busy", busy / 100.0, CARD_BAR, &if s.vitals.gpu.is_some() { format!("{busy:.0} %") } else { "\u{2013}".to_owned() }, 56.0, 48.0);
    y += 16.0;
    let clk = s.vitals.gpu_clock.map_or_else(|| "\u{2013}".to_owned(), |m| format!("{m} MHz"));
    draw_kv(c, left, right, y, k, "Shader clock", &clk, None, TEXT);
    y + 18.0
}

fn draw_display_section(c: &mut Canvas, s: &Snapshot, left: f32, right: f32, mut y: f32, k: f32) -> f32 {
    let v = &s.vitals;
    draw_section_head(c, left, y, k, "DISPLAY");
    y += 15.0;
    draw_kv(c, left, right, y, k, "Output", &format!("{} \u{d7} {}", v.output.0, v.output.1), Some("SDR"), TEXT);
    y += 15.0;
    let (rw, rh) = v.render.unwrap_or(v.output);
    let rpct = if v.output.0 > 0 { ((rw as f32 / v.output.0 as f32) * 100.0).round() as i32 } else { 100 };
    draw_kv(c, left, right, y, k, "Render", &format!("{rw} \u{d7} {rh}"), Some(&format!("{rpct}%")), TEXT);
    y += 15.0;
    let up_name = if v.upscaler.is_empty() { "Native" } else { v.upscaler.as_str() };
    let up_q = v.quality.unwrap_or("Native");
    draw_kv(c, left, right, y, k, "Upscaler", up_name, Some(up_q), TEXT);
    y += 15.0;
    let rt_txt = if v.rt_on { "On" } else { "Off" };
    draw_kv(c, left, right, y, k, "Ray tracing", rt_txt, None, TEXT);
    y += 15.0;
    draw_kv(c, left, right, y, k, "Ray regen", rt_txt, if v.rt_on { Some("Refl \u{b7} Light") } else { None }, TEXT);
    y += 15.0;
    draw_kv(c, left, right, y, k, "Build", &v.build, None, TEXT);
    y + 18.0
}

fn draw_legend_cell(c: &mut Canvas, x: f32, y: f32, cell_w: f32, k: f32, col: [u8; 3], name: &str, val: &str) {
    let sq = (6.0 * k).max(5.0);
    c.bar(x, (y + 4.5) * k, sq, sq, col, 1.0);
    c.text(x + sq + 5.0 * k, y * k, 11.0 * k, 400, LABEL, 1.0, Align::Left, name);
    c.text(x + cell_w, y * k, 11.0 * k, 500, TEXT, 1.0, Align::Right, val);
}

fn draw_memory_section(c: &mut Canvas, s: &Snapshot, left: f32, right: f32, mut y: f32, k: f32, show_tracked: bool) -> f32 {
    let v = &s.vitals;
    draw_section_head(c, left, y, k, "MEMORY");
    y += 15.0;
    let (vram_val, vram_pct, vram_lim) = match v.vram {
        Some((used, budget)) => {
            let p = (used as f64 / budget.max(1) as f64) as f32;
            (format!("{:.2} / {:.1} GiB", gib(used), gib(budget)), p, p >= 0.96)
        }
        None => ("\u{2013}".to_owned(), 0.0, false),
    };
    draw_bar_row(c, left, right, y, k, "VRAM resident", vram_pct, if vram_lim { LIMIT } else { VRAM_BAR }, &vram_val, 92.0, 96.0);
    y += 16.0;

    if show_tracked {
        c.text(left, y * k, 10.0 * k, 400, DIM, 1.0, Align::Left, "Tracked allocations");
        y += 13.5;
        let gap = 14.0 * k;
        let cw = (right - left - gap) * 0.5;
        let p = &v.vram_pools;
        draw_legend_cell(c, left, y, cw, k, HEAP_IMAGES, "Images", &format!("{:.2}", gib(p[0])));
        draw_legend_cell(c, left + cw + gap, y, cw, k, HEAP_TITLE, "Title", &format!("{:.2}", gib(p[1])));
        y += 15.0;
        draw_legend_cell(c, left, y, cw, k, HEAP_HOST, "Host", &format!("{:.2}", gib(p[2])));
        draw_legend_cell(c, left + cw + gap, y, cw, k, HEAP_TEX, "Textures", &format!("{:.2}", gib(p[3])));
        y += 16.0;
    }

    let rss = v.ram_own.map_or_else(|| "\u{2013}".to_owned(), |b| format!("{:.1} GiB", gib(b)));
    draw_kv(c, left, right, y, k, "Process RSS", &rss, None, TEXT);
    y + 18.0
}

fn draw_footer(c: &mut Canvas, s: &Snapshot, left: f32, right: f32, y: f32, k: f32) {
    let gpu = if s.vitals.gpu_name.is_empty() { "GPU" } else { s.vitals.gpu_name.as_str() };
    c.text(left, y * k, 9.8 * k, 400, DIM, 1.0, Align::Left, &gpu.to_ascii_uppercase());
    c.text(right, y * k, 9.8 * k, 400, DIM, 1.0, Align::Right, &format!("FRAME {:06}", s.frame_count));
}

fn finish_canvas(mut c: Canvas, k: f32) -> Canvas {
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };
    c
}

/// Level 2 — `FPS`: compact header, big FPS, lows, CPU & GPU bars.
pub(super) fn paint_fps(s: &Snapshot, height: u32) -> Canvas {
    let k = super::small::scale(height) * panels::scale();
    let tall = PAD + 10.0 + 44.0 + 17.0 + 19.0 + PAD - 2.0;
    let mut c = Canvas::new((WIDTH * k).ceil() as u32, (tall * k).ceil() as u32);
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };
    let (left, right) = (PAD * k, (WIDTH - PAD) * k);
    draw_header_and_cpu_gpu(&mut c, s, left, right, k);
    finish_canvas(c, k)
}

/// Level 3 — `Frame Timing`: FPS + frametime graph + P50/P95/P99/MAX + CARD + footer.
pub(super) fn paint_frame_timing(s: &Snapshot, height: u32) -> Canvas {
    let k = super::small::scale(height) * panels::scale();
    let tall = PAD + 10.0 + 44.0 + 36.0 + 36.0 + 9.0 + 20.0 + 15.0 + 16.0 + 18.0 + 15.0 + PAD - 2.0;
    let mut c = Canvas::new((WIDTH * k).ceil() as u32, (tall * k).ceil() as u32);
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };
    let (left, right) = (PAD * k, (WIDTH - PAD) * k);
    let y = draw_header_and_cpu_gpu(&mut c, s, left, right, k);
    let y = draw_frame_timing_block(&mut c, s, left, right, y, k);
    draw_footer(&mut c, s, left, right, y + 1.0, k);
    finish_canvas(c, k)
}

/// Level 4 — `Full`: Frame Timing + DISPLAY + MEMORY (Tracked allocations 2x2) + footer.
pub(super) fn paint_full(s: &Snapshot, height: u32) -> Canvas {
    let k = super::small::scale(height) * panels::scale();
    let tall = PAD + 10.0 + 44.0 + 36.0 + 36.0 + 9.0 + 20.0 + 15.0 + 16.0 + 18.0
        + (15.0 + 15.0 * 5.0 + 18.0)                    // DISPLAY (6 rows)
        + (15.0 + 16.0 + 13.5 + 15.0 + 16.0 + 18.0)     // MEMORY + Tracked 2x2 + RSS
        + 15.0 + PAD - 2.0;
    let mut c = Canvas::new((WIDTH * k).ceil() as u32, (tall * k).ceil() as u32);
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };
    let (left, right) = (PAD * k, (WIDTH - PAD) * k);
    let y = draw_header_and_cpu_gpu(&mut c, s, left, right, k);
    let y = draw_frame_timing_block(&mut c, s, left, right, y, k);
    let y = draw_display_section(&mut c, s, left, right, y, k);
    let y = draw_memory_section(&mut c, s, left, right, y, k, true);
    draw_footer(&mut c, s, left, right, y + 1.0, k);
    finish_canvas(c, k)
}

/// Level 5 — `Ultra`: Full + UPSCALING + VRAM ALLOCATED + CPU (Process % + top 3 threads) + footer.
pub(super) fn paint_ultra(s: &Snapshot, height: u32) -> Canvas {
    let k = super::small::scale(height) * panels::scale();
    let thread_rows = s.vitals.top_threads.len().max(1);
    let tall = PAD + 10.0 + 44.0 + 36.0 + 36.0 + 9.0 + 20.0 + 15.0 + 16.0 + 18.0
        + (15.0 + 15.0 * 5.0 + 18.0)                    // DISPLAY (6 rows)
        + (15.0 + 16.0 + 18.0)                          // MEMORY (VRAM resident + RSS)
        + (15.0 + 15.0 * 4.0 + 18.0)                    // UPSCALING (5 rows)
        + (15.0 + 16.0 + 15.0 * 5.0 + 18.0)             // VRAM ALLOCATED (heap + 5 rows)
        + (15.0 + 15.0 + 15.0 * thread_rows as f32 + 18.0) // CPU (Process + threads)
        + 15.0 + PAD - 2.0;
    let mut c = Canvas::new((WIDTH * k).ceil() as u32, (tall * k).ceil() as u32);
    c.k = k;
    c.halo = if panels::opacity() < 0.3 { 1.0 } else { 0.0 };
    let (left, right) = (PAD * k, (WIDTH - PAD) * k);
    let v = &s.vitals;

    let y = draw_header_and_cpu_gpu(&mut c, s, left, right, k);
    let y = draw_frame_timing_block(&mut c, s, left, right, y, k);
    let y = draw_display_section(&mut c, s, left, right, y, k);
    let mut y = draw_memory_section(&mut c, s, left, right, y, k, false);

    // UPSCALING section
    draw_section_head(&mut c, left, y, k, "UPSCALING");
    y += 15.0;
    let preset = v.quality.unwrap_or("native");
    let up_active = if v.upscaler.is_empty() { "Native" } else { v.upscaler.as_str() };
    let fg_on = s.generation.0 > 1;
    draw_kv(&mut c, left, right, y, k, "Upscaler preset", preset, None, TEXT);
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Upscaler active", up_active, None, TEXT);
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Frame gen configured", if fg_on { "On" } else { "Off" }, None, TEXT);
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Frame gen active", if fg_on { "On" } else { "Off" }, None, if fg_on { LEAF } else { TEXT });
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Generated frames", &format!("{}", if fg_on { s.generation.0.saturating_sub(1) } else { 0 }), None, TEXT);
    y += 18.0;

    // VRAM ALLOCATED section
    draw_section_head(&mut c, left, y, k, "VRAM ALLOCATED");
    y += 15.0;
    let p = &v.vram_pools;
    let rt_b = p[4];
    let tex_b = p[0] + p[3];
    let rtv_b = p[5];
    let buf_b = p[6];
    let oth_b = p[7];
    let heap_total = p[8].max(1);
    let budget_b = v.vram.map_or(heap_total, |(_, b)| b.max(heap_total));

    let bx = left + 86.0 * k;
    let bw = (right - 66.0 * k - bx).max(36.0 * k);
    let by = (y + 6.5) * k;
    let bh = (4.5 * k).max(3.0);
    c.text(left, y * k, 11.5 * k, 400, LABEL, 1.0, Align::Left, "Device heap");
    c.bar(bx, by, bw, bh, TEXT, 0.14);
    let denom = budget_b as f32;
    let s1 = (rt_b as f32 / denom).clamp(0.0, 1.0);
    let s2 = (tex_b as f32 / denom).clamp(0.0, 1.0 - s1);
    let s3 = (rtv_b as f32 / denom).clamp(0.0, 1.0 - s1 - s2);
    let s4 = (buf_b as f32 / denom).clamp(0.0, 1.0 - s1 - s2 - s3);
    c.bar(bx, by, bw * s1, bh, HEAP_IMAGES, 1.0);
    c.bar(bx + bw * s1, by, bw * s2, bh, HEAP_TITLE, 1.0);
    c.bar(bx + bw * (s1 + s2), by, bw * s3, bh, HEAP_TEX, 1.0);
    c.bar(bx + bw * (s1 + s2 + s3), by, bw * s4, bh, HEAP_HOST, 1.0);
    c.text(right, y * k, 11.5 * k, 600, TEXT, 1.0, Align::Right, &format!("{:.2} GiB", gib(p[8])));
    y += 16.0;
    draw_kv(&mut c, left, right, y, k, "Acceleration structures", &format!("{:.2} GiB", gib(rt_b)), None, TEXT);
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Textures", &format!("{:.2} GiB", gib(tex_b)), None, TEXT);
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Render targets", &format!("{:.2} GiB", gib(rtv_b)), None, TEXT);
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Buffers", &format!("{:.2} GiB", gib(buf_b)), None, TEXT);
    y += 15.0;
    draw_kv(&mut c, left, right, y, k, "Other", &format!("{:.2} GiB", gib(oth_b)), None, TEXT);
    y += 18.0;

    // CPU section
    draw_section_head(&mut c, left, y, k, "CPU");
    y += 15.0;
    let proc_pct = v.cpu_own.map_or_else(|| "\u{2013}".to_owned(), |pc| format!("{:.0} %", pc * v.cpu_cores.max(1) as f32));
    draw_kv(&mut c, left, right, y, k, "Process", &proc_pct, None, TEXT);
    y += 15.0;
    if v.top_threads.is_empty() {
        draw_kv(&mut c, left, right, y, k, "Threads", "sampling\u{2026}", None, LABEL);
        y += 15.0;
    } else {
        for &(tid, pct) in &v.top_threads {
            draw_kv(&mut c, left, right, y, k, &format!("title {tid}"), &format!("{pct:.1} %"), None, TEXT);
            y += 15.0;
        }
    }
    y += 3.0;

    draw_footer(&mut c, s, left, right, y + 1.0, k);
    finish_canvas(c, k)
}
