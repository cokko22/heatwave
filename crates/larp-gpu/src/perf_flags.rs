//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Every optimization defaults to ON; set `<FLAG>=0` or `<FLAG>=off` to
//! disable it for A/B testing without rebuilding.

use std::sync::OnceLock;

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on(std::env::var_os(var).as_deref());
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Whether a flag's value leaves its optimization on: unset, or anything but
/// `0` / `off`. The value is trimmed first: `set LARP_OPT_COPY_BATCH=0 ` in a
/// `.cmd` keeps the space, and the switch must still turn the path off.
fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
}

#[inline]
pub(crate) fn fast_heap_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_FAST_HEAP_TABLES", "fast heap table cache")
}

#[inline]
pub(crate) fn opt_copy_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_COPY_BATCH",
        "copy-upload batching & coalescing",
    )
}

#[inline]
pub(crate) fn opt_view_mirror() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_VIEW_MIRROR",
        "descriptor view mirror fast path",
    )
}

#[inline]
pub(crate) fn opt_list_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_LIST_REUSE",
        "command-list reset/recycle fast path",
    )
}

#[inline]
pub(crate) fn opt_release_held() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_RELEASE_HELD",
        "non-blocking release_held + bounded COM reaper",
    )
}

/// Whether to install the title's native fence wait detour on supported builds.
pub fn opt_fence_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_FENCE_WAIT", "title fence wait")
}

#[inline]
pub(crate) fn opt_skip_untouched_lists() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_SKIP_UNTOUCHED_LISTS",
        "skip submitting untouched title command lists",
    )
}

/// Whether small AMD cards pack small GPU-owned host copies into heaps.
/// An explicit `LARP_PACK_COPIES` value wins; otherwise the path is enabled
/// only for AMD adapters with less than 10 GiB of dedicated memory.
pub(crate) fn pack_copies() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var_os("LARP_PACK_COPIES");
        let on = asked.as_deref().map_or_else(
            || {
                crate::host::host().is_some_and(|host| {
                    let memory = host.adapter_memory();
                    host.is_amd() && memory != 0 && memory < (10 << 30)
                })
            },
            |value| flag_on(Some(value)),
        );
        tracing::info!(on, "perf: small GPU-owned copy heaps (LARP_PACK_COPIES)");
        on
    })
}

/// Whether the larger owned-copy heap path is enabled. This switch is kept
/// separate from `LARP_PACK_COPIES`, which covers only copies no larger than
/// 64 KiB on small AMD cards.
pub(crate) fn owned_slab() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OWNED_SLAB", "GPU-owned copy slabs")
}

/// `LARP_PASS_ECHO=1` restores the old buffer-view pass re-queue behavior.
pub(crate) fn pass_echo() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_PASS_ECHO").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "on" | "true" | "yes"
            )
        });
        tracing::info!(
            old_echo = on,
            "descriptor buffer-view pass echo compatibility (LARP_PASS_ECHO)"
        );
        on
    })
}

/// Whether to forward the console's secondary mip bias to the host's
/// sampler.
pub(crate) fn secondary_bias() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_SECONDARY_BIAS",
        "console secondary sampler LOD bias",
    )
}

/// Skip ray-query dispatches that name unbuilt TLAS allocations in structure memory.
pub(crate) fn drop_unbuilt_rt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_DROP_UNBUILT_RT",
        "drop dispatches of unbuilt TLASes",
    )
}

#[cfg(test)]
mod tests {
    use super::{flag_on, pack_copies_for};
    use std::ffi::OsStr;

    #[test]
    fn unset_or_other_values_leave_the_optimization_on() {
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        assert!(flag_on(Some(OsStr::new("on"))));
        assert!(flag_on(Some(OsStr::new(""))));
    }

    #[test]
    fn zero_or_off_turn_it_off_even_with_spaces() {
        for v in ["0", "off", "OFF", "Off", "0 ", " 0", "off ", "\t0\r\n"] {
            assert!(
                !flag_on(Some(OsStr::new(v))),
                "{v:?} should turn the flag off"
            );
        }
    }

    #[test]
    fn packed_copies_default_only_on_small_amd_adapters() {
        assert!(pack_copies_for(None, true, 8 << 30));
        assert!(!pack_copies_for(None, true, 10 << 30));
        assert!(!pack_copies_for(None, false, 8 << 30));
        assert!(pack_copies_for(Some(true), false, 16 << 30));
        assert!(!pack_copies_for(Some(false), true, 8 << 30));
    }
}

#[cfg(test)]
fn pack_copies_for(asked: Option<bool>, amd: bool, memory: u64) -> bool {
    asked.unwrap_or(amd && memory != 0 && memory < (10 << 30))
}
