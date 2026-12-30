//! The in-game `Mods` tab inside Heatwave's native `F10` overlay menu.
//! Gives live, zero-crash control over:
//! - Performance overlay (mode, corner, size, background opacity) — instant
//! - Display mode (Windowed / Borderless) — instant via `larp_gpu::set_borderless`
//! - Installed mods (`mods\` <-> `mods\.disabled\`) — next start
//! - VISE plugins (`bin\plugins\` <-> `bin\plugins\.disabled\`) — next start
//! - Quick actions (Refresh list, BogdyMenu hotkey hint)

use std::path::{Path, PathBuf};

use larp_gpu::overlay::{self, Band, Panel, Tone, panels, perf};

use super::menu::{
    BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, UP, keep_cursor_in_view, rule, row,
    span, title_row, wrap, ABOUT_ROWS, COLUMNS, EFFECT_ROWS, LABEL_AT, PAGE_COUNT, TAB_MODS,
    VALUE_AT, VISIBLE, WHEN_AT,
};
use super::State;

const CORNERS: &[(&str, &str)] = &[
    ("top-left", "Top Left"),
    ("top-center", "Top Middle"),
    ("top-right", "Top Right"),
    ("bottom-left", "Bottom Left"),
    ("bottom-center", "Bottom Middle"),
    ("bottom-right", "Bottom Right"),
];

const SCALES: &[&str] = &["75", "85", "90", "95", "100", "110", "120", "135", "150", "175", "200"];
const BG_OPACITIES: &[&str] = &["0", "10", "20", "30", "45", "60", "80", "95"];

const OVERLAY_MODES: &[(perf::Size, &str)] = &[
    (perf::Size::Off, "Off"),
    (perf::Size::Small, "Mini"),
    (perf::Size::Fps, "FPS"),
    (perf::Size::Large, "Frame Timing"),
    (perf::Size::Medium, "Full"),
    (perf::Size::Ultra, "Ultra"),
];

#[derive(Clone, Debug)]
struct DiskEntry {
    name: String,
    kind: &'static str, // "mod" or "plugin"
    active_dir: PathBuf,
    disabled_dir: PathBuf,
    enabled: bool,
    locked: bool,
}

#[derive(Clone, Debug)]
enum ModRow {
    OverlayMode,
    OverlayCorner,
    OverlayScale,
    OverlayBg,
    DisplayMode,
    Entry(DiskEntry),
    BogdyHint,
    Refresh,
}

fn app_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .map(|bin| {
            if bin
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
            {
                bin.parent().unwrap_or(&bin).to_path_buf()
            } else {
                bin
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

fn is_locked(kind: &str, name: &str) -> bool {
    let lo = name.to_ascii_lowercase();
    if kind == "plugin" {
        return lo == "just-quit.asi" || lo == "vise-luau.asi" || lo == "heatwave-menu.asi";
    }
    lo == "vicehook.dll" || lo.starts_with("heatwave_bench") || lo == "hw_quick_car.luau"
}

fn scan_folder(active_dir: &Path, kind: &'static str, exts: &[&str]) -> Vec<DiskEntry> {
    let disabled_dir = active_dir.join(".disabled");
    let mut out = Vec::new();
    for (dir, enabled) in [(active_dir, true), (disabled_dir.as_path(), false)] {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for item in rd.flatten() {
            let p = item.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lo = name.to_ascii_lowercase();
            if lo.ends_with(".bak") || lo.ends_with(".vise-bak") {
                continue;
            }
            let ok_ext = exts.iter().any(|e| lo.ends_with(e));
            if !ok_ext {
                continue;
            }
            out.push(DiskEntry {
                name: name.to_owned(),
                kind,
                active_dir: active_dir.to_path_buf(),
                disabled_dir: disabled_dir.clone(),
                enabled,
                locked: is_locked(kind, name),
            });
        }
    }
    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

fn build_rows() -> Vec<ModRow> {
    let root = app_root();
    let mut rows = vec![
        ModRow::OverlayMode,
        ModRow::OverlayCorner,
        ModRow::OverlayScale,
        ModRow::OverlayBg,
        ModRow::DisplayMode,
    ];
    for e in scan_folder(&root.join("mods"), "mod", &[".asi", ".dll"]) {
        rows.push(ModRow::Entry(e));
    }
    for e in scan_folder(&root.join("bin").join("plugins"), "plugin", &[".asi"]) {
        rows.push(ModRow::Entry(e));
    }
    rows.push(ModRow::BogdyHint);
    rows.push(ModRow::Refresh);
    rows
}

fn corner_idx() -> usize {
    let raw = std::env::var("LARP_PERF_CORNER")
        .or_else(|_| std::env::var("LARP_PANEL_CORNER"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (r, b) = panels::sides();
    if let Some(i) = CORNERS.iter().position(|(k, _)| *k == raw.trim()) {
        return i;
    }
    match (r, b) {
        (false, false) => 0,
        (true, false) => 2,
        (false, true) => 3,
        (true, true) => 5,
    }
}

fn nearest_idx(list: &[&str], target: u32) -> usize {
    list.iter()
        .enumerate()
        .min_by_key(|(_, s)| s.parse::<u32>().unwrap_or(100).abs_diff(target))
        .map_or(0, |(i, _)| i)
}

fn row_choice_count(r: &ModRow) -> usize {
    match r {
        ModRow::OverlayMode => OVERLAY_MODES.len(),
        ModRow::OverlayCorner => CORNERS.len(),
        ModRow::OverlayScale => SCALES.len(),
        ModRow::OverlayBg => BG_OPACITIES.len(),
        ModRow::DisplayMode => 2,
        _ => 0,
    }
}

fn row_current_idx(r: &ModRow) -> usize {
    match r {
        ModRow::OverlayMode => {
            let cur = perf::size();
            OVERLAY_MODES.iter().position(|(s, _)| *s == cur).unwrap_or(0)
        }
        ModRow::OverlayCorner => corner_idx(),
        ModRow::OverlayScale => nearest_idx(SCALES, (panels::scale() * 100.0).round() as u32),
        ModRow::OverlayBg => nearest_idx(BG_OPACITIES, (panels::opacity() * 100.0).round() as u32),
        ModRow::DisplayMode => {
            let dm = std::env::var("LARP_DISPLAY_MODE").unwrap_or_default().to_ascii_lowercase();
            usize::from(dm != "windowed")
        }
        _ => 0,
    }
}

fn row_choice_label(r: &ModRow, idx: usize) -> String {
    match r {
        ModRow::OverlayMode => OVERLAY_MODES[idx.min(OVERLAY_MODES.len() - 1)].1.to_owned(),
        ModRow::OverlayCorner => CORNERS[idx.min(CORNERS.len() - 1)].1.to_owned(),
        ModRow::OverlayScale => format!("{}%", SCALES[idx.min(SCALES.len() - 1)]),
        ModRow::OverlayBg => format!("{}%", BG_OPACITIES[idx.min(BG_OPACITIES.len() - 1)]),
        ModRow::DisplayMode => if idx == 0 { "Windowed" } else { "Borderless" }.to_owned(),
        _ => String::new(),
    }
}

fn apply_edit(s: &mut State, r: &ModRow, idx: usize) {
    match r {
        ModRow::OverlayMode => {
            let (sz, name) = OVERLAY_MODES[idx.min(OVERLAY_MODES.len() - 1)];
            perf::set_size(sz);
            s.menu.note = Some(format!("Performance overlay -> {name} (F9 cycles)"));
        }
        ModRow::OverlayCorner => {
            let (key, name) = CORNERS[idx.min(CORNERS.len() - 1)];
            panels::set("panel_corner", key);
            s.menu.note = Some(format!("Overlay corner -> {name}"));
        }
        ModRow::OverlayScale => {
            let val = SCALES[idx.min(SCALES.len() - 1)];
            panels::set("panel_scale", val);
            s.menu.note = Some(format!("Overlay size -> {val}%"));
        }
        ModRow::OverlayBg => {
            let val = BG_OPACITIES[idx.min(BG_OPACITIES.len() - 1)];
            panels::set("panel_opacity", val);
            s.menu.note = Some(format!("Overlay background -> {val}%"));
        }
        ModRow::DisplayMode => {
            let borderless = idx != 0;
            let ok = larp_gpu::set_borderless(borderless);
            s.menu.note = Some(if ok {
                format!("Display mode -> {}", if borderless { "Borderless" } else { "Windowed" })
            } else {
                "Display mode switch is not ready yet.".to_owned()
            });
        }
        _ => {}
    }
}

fn toggle_disk_entry(s: &mut State, e: &DiskEntry) {
    if e.locked {
        s.menu.note = Some(format!("{} is locked (core/system file).", e.name));
        return;
    }
    let (from, to, target_state) = if e.enabled {
        (e.active_dir.join(&e.name), e.disabled_dir.join(&e.name), "OFF")
    } else {
        (e.disabled_dir.join(&e.name), e.active_dir.join(&e.name), "ON")
    };
    if let Some(parent) = to.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::rename(&from, &to) {
        Ok(()) => s.menu.note = Some(format!("{} -> {target_state} (applies next start).", e.name)),
        Err(err) => s.menu.note = Some(format!("Could not toggle {}: {err}", e.name)),
    }
}

pub(super) fn act_on_mods(s: &mut State, act: u32) {
    let rows = build_rows();
    if rows.is_empty() {
        return;
    }
    let at = s.menu.cursor[TAB_MODS].min(rows.len() - 1);
    let cur = &rows[at];
    s.menu.note = None;

    if let Some(e) = s.menu.edit {
        let n = row_choice_count(cur);
        if n == 0 {
            s.menu.edit = None;
            return;
        }
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            apply_edit(s, cur, e);
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }

    if act & UP != 0 {
        s.menu.cursor[TAB_MODS] = (at + rows.len() - 1) % rows.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[TAB_MODS] = (at + 1) % rows.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (TAB_MODS + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (TAB_MODS + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 {
        match cur {
            ModRow::Entry(e) => toggle_disk_entry(s, &e),
            ModRow::BogdyHint => {
                s.menu.note = Some("BogdyMenu opens with F2 or RB + D-Pad Left.".to_owned());
            }
            ModRow::Refresh => {
                s.menu.note = Some("Mod & plugin list refreshed.".to_owned());
            }
            _ => s.menu.edit = Some(row_current_idx(cur)),
        }
    } else if act & BACK != 0 {
        super::menu::close(s);
        return;
    }
    keep_cursor_in_view(s);
}

fn row_info(r: &ModRow) -> (String, String, &'static str, Tone, &'static str) {
    match r {
        ModRow::OverlayMode => (
            "Performance Overlay".to_owned(),
            row_choice_label(r, row_current_idx(r)),
            "now",
            Tone::Now,
            "Switch between Off, Mini, FPS, Frame Timing, Full, and Ultra live (F9 cycles).",
        ),
        ModRow::OverlayCorner => (
            "Overlay Corner".to_owned(),
            row_choice_label(r, row_current_idx(r)),
            "now",
            Tone::Now,
            "Move the performance overlay between any of the 6 screen positions live.",
        ),
        ModRow::OverlayScale => (
            "Overlay Size".to_owned(),
            row_choice_label(r, row_current_idx(r)),
            "now",
            Tone::Now,
            "Scale the in-game performance overlay up or down live.",
        ),
        ModRow::OverlayBg => (
            "Overlay Background".to_owned(),
            row_choice_label(r, row_current_idx(r)),
            "now",
            Tone::Now,
            "Adjust glass background opacity (0% = fully transparent).",
        ),
        ModRow::DisplayMode => (
            "Display Mode".to_owned(),
            row_choice_label(r, row_current_idx(r)),
            "now",
            Tone::Now,
            "Switch the live game window between Windowed and Borderless fullscreen.",
        ),
        ModRow::Entry(e) => {
            let label = format!("{}  {}", if e.kind == "plugin" { "[VISE]" } else { "[MOD] " }, e.name);
            let val = if e.locked {
                if e.enabled { "ON (locked)" } else { "OFF (locked)" }
            } else if e.enabled {
                "ON"
            } else {
                "OFF"
            };
            let tag = if e.locked { "locked" } else { "next start" };
            let tone = if e.locked { Tone::Fixed } else { Tone::Later };
            let about = if e.locked {
                "System/core file kept locked so mods and scripts load cleanly."
            } else {
                "Press Enter to toggle this mod ON/OFF (moves between active and .disabled\\)."
            };
            (label, val.to_owned(), tag, tone, about)
        }
        ModRow::BogdyHint => (
            "BogdyMenu Trainer".to_owned(),
            "F2 / RB+Left".to_owned(),
            "hotkey",
            Tone::Dim,
            "Installed via ViceHook.dll. Press F2 (or RB + D-Pad Left) in-game to open.",
        ),
        ModRow::Refresh => (
            "Refresh Mod List".to_owned(),
            "Enter".to_owned(),
            "now",
            Tone::Now,
            "Rescan mods\\ and bin\\plugins\\ immediately.",
        ),
    }
}

pub(super) fn show_mods(s: &State) {
    let list = build_rows();
    let at = s.menu.cursor[TAB_MODS].min(list.len().saturating_sub(1));
    let top = s.menu.top[TAB_MODS];
    let mut rows = Vec::new();
    rows.push(title_row(TAB_MODS));
    rows.push(row(
        Band::Plain,
        vec![
            span(1, "Live overlay, display mode & installed mods (zero-crash native menu)", Tone::Dim),
            span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim),
        ],
    ));
    rows.push(rule());

    for slot in 0..VISIBLE {
        let Some(item) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        let (label, value, tag, tag_tone, _) = row_info(item);
        let mut spans = vec![span(LABEL_AT, label, if selected { Tone::Heading } else { Tone::Text })];
        if selected && let Some(e) = s.menu.edit {
            spans.push(span(VALUE_AT, format!("< {} >", row_choice_label(item, e)), Tone::Value));
        } else {
            spans.push(span(VALUE_AT, value, if tag_tone == Tone::Fixed { Tone::Fixed } else { Tone::Value }));
        }
        spans.push(span(WHEN_AT, tag, tag_tone));
        rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
    }

    rows.push(rule());
    let selected_about = list.get(at).map(|r| row_info(r).4).unwrap_or("");
    let mut about = wrap(selected_about, (COLUMNS - 2) as usize);
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }

    let eff = "Overlay & Display Mode apply live. Mod toggles apply on next launch.";
    let mut effect = wrap(eff, (COLUMNS - 2) as usize);
    effect.resize(EFFECT_ROWS, String::new());
    for line in effect.into_iter().take(EFFECT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Now)]));
    }

    let status = s.menu.note.clone().unwrap_or_else(|| format!("Root: {}", app_root().display()));
    rows.push(row(Band::Plain, vec![span(1, status, Tone::Later)]));
    rows.push(rule());
    let hints = if s.menu.edit.is_some() {
        "Left/Right choose   Enter set   Esc cancel"
    } else {
        "Up/Down move  Left/Right tab  Enter toggle/edit  Esc close  F10 hide"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel { columns: COLUMNS, rows });
}
