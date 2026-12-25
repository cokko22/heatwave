//! Crowd and traffic density (`LARP_CROWD_DENSITY`, `LARP_TRAFFIC_DENSITY`,
//! `0` to `1.5`; unset or `1`: nothing placed), build 1.0.2.1 only.
//!
//! The title's population density getters return an `f32` multiplier in
//! `xmm0`; each is detoured and its result multiplied, so ambient
//! pedestrians, scenario peds, road traffic and parked vehicles scale
//! without touching assets. Fewer of them is less CPU and fewer draws in
//! dense scenes. The desired-count fraction takes the crowd scale capped
//! at 1.
//!
//! Ported from skuza-oss/vodka v0.7.2 (GPL-3.0): `larp_hle::population`,
//! its `apps/larp/src/hooks.rs` detours and the `larp_game::hooks`
//! table (larpcity #2563). Here it is read once at start from the
//! environment instead of live settings rows.

use std::sync::atomic::{AtomicU32, AtomicUsize};

use larp_game::hooks::Function;

/// BLAKE3 of the build the table is for (1.0.2.1).
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `sub rsp, 48h; vmovaps [rsp+30h], xmm7`.
const PED_DESIRED_SCALE: Function = Function {
    rva: 0x4_0580,
    entry: &[0x48, 0x83, 0xEC, 0x48, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x30],
    rip_relative: &[],
};
/// `vmovss xmm0, [rip+disp32]` leaves returning a multiplier.
const PED_DENSITY: Function = Function {
    rva: 0x4ED_4F00,
    entry: &[0xC5, 0xFA, 0x10, 0x05, 0x78, 0x09, 0xF0, 0x01],
    rip_relative: &[4],
};
const PED_SCENARIO_DENSITY: Function = Function {
    rva: 0xE_9F40,
    entry: &[0xC5, 0xFA, 0x10, 0x05, 0x3C, 0xB9, 0xCE, 0x06],
    rip_relative: &[4],
};
const VEHICLE_DENSITY: Function = Function {
    rva: 0x513_F300,
    entry: &[0xC5, 0xFA, 0x10, 0x05, 0x0C, 0x8A, 0x36, 0x05],
    rip_relative: &[4],
};
const VEHICLE_PARKED_DENSITY: Function = Function {
    rva: 0x4F5_66A0,
    entry: &[0xC5, 0xFA, 0x10, 0x05, 0x78, 0x16, 0x55, 0x05],
    rip_relative: &[4],
};

static ORIG_PED_DESIRED_SCALE: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_SCENARIO_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEHICLE_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEHICLE_PARKED_DENSITY: AtomicUsize = AtomicUsize::new(0);

static CROWD_CAP: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static CROWD: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static TRAFFIC: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

macro_rules! scaled {
    ($name:ident, $orig:ident, $scale:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            core::arch::naked_asm!(
                "sub rsp, 0x28",
                "call qword ptr [rip + {orig}]",
                "vmulss xmm0, xmm0, dword ptr [rip + {scale}]",
                "add rsp, 0x28",
                "ret",
                orig = sym $orig,
                scale = sym $scale,
            )
        }
    };
}

scaled!(ped_desired_scale, ORIG_PED_DESIRED_SCALE, CROWD_CAP);
scaled!(ped_density, ORIG_PED_DENSITY, CROWD);
scaled!(ped_scenario_density, ORIG_PED_SCENARIO_DENSITY, CROWD);
scaled!(vehicle_density, ORIG_VEHICLE_DENSITY, TRAFFIC);
scaled!(vehicle_parked_density, ORIG_VEHICLE_PARKED_DENSITY, TRAFFIC);

/// A scale from the environment: `0..=1.5`, or `None` (unset, unreadable, 1).
fn scale(name: &str) -> Option<f32> {
    let v: f32 = std::env::var(name).ok()?.trim().parse().ok()?;
    let v = if v.is_finite() { v.clamp(0.0, 1.5) } else { return None };
    ((v - 1.0).abs() > f32::EPSILON).then_some(v)
}

/// Places the detours whose scale is set. Before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    let (crowd, traffic) = (scale("LARP_CROWD_DENSITY"), scale("LARP_TRAFFIC_DENSITY"));
    if crowd.is_none() && traffic.is_none() {
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("population: no density hooks for this build; LARP_CROWD_DENSITY / LARP_TRAFFIC_DENSITY do nothing");
        return;
    }
    use std::sync::atomic::Ordering::Release;
    let place = |name: &str, f: &Function, hook: usize, slot: &AtomicUsize| -> bool {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`; the detour compares the prologue first; no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, slot) } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("population: {name} at title+{:#x} not placed: {e}", f.rva);
                false
            }
        }
    };
    if let Some(s) = crowd {
        // Scales stored before the detours go in: no title thread runs yet.
        CROWD.store(s.to_bits(), Release);
        CROWD_CAP.store(s.min(1.0).to_bits(), Release);
        let all = place("ped desired scale", &PED_DESIRED_SCALE, ped_desired_scale as *const () as usize, &ORIG_PED_DESIRED_SCALE)
            & place("ped density", &PED_DENSITY, ped_density as *const () as usize, &ORIG_PED_DENSITY)
            & place("ped scenario density", &PED_SCENARIO_DENSITY, ped_scenario_density as *const () as usize, &ORIG_PED_SCENARIO_DENSITY);
        tracing::info!(scale = s, complete = all, "population: crowd density (LARP_CROWD_DENSITY)");
    }
    if let Some(s) = traffic {
        TRAFFIC.store(s.to_bits(), Release);
        let all = place("vehicle density", &VEHICLE_DENSITY, vehicle_density as *const () as usize, &ORIG_VEHICLE_DENSITY)
            & place("vehicle parked density", &VEHICLE_PARKED_DENSITY, vehicle_parked_density as *const () as usize, &ORIG_VEHICLE_PARKED_DENSITY);
        tracing::info!(scale = s, complete = all, "population: traffic density (LARP_TRAFFIC_DENSITY)");
    }
}
