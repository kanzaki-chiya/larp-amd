//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Every optimization defaults to ON; set `<FLAG>=0` or `<FLAG>=off` to
//! disable it for A/B testing without rebuilding.

use std::sync::OnceLock;

pub(crate) fn barrier_merge() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_off(&ON, "LARP_OPT_BARRIER_MERGE", "merge compatible global barriers")
}

pub(crate) fn submit_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_SUBMIT_TABLES", "fast submission and draw tables")
}

#[inline]
pub(crate) fn env_bool_default_off(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = std::env::var_os(var).is_some_and(|v| {
            v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true")
        });
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = std::env::var_os(var)
            .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"));
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

#[inline]
pub(crate) fn fast_heap_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_FAST_HEAP_TABLES", "fast heap table cache")
}

#[inline]
pub(crate) fn opt_copy_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_COPY_BATCH", "copy-upload batching & coalescing")
}

#[inline]
pub(crate) fn opt_view_mirror() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_VIEW_MIRROR", "descriptor view mirror fast path")
}

#[inline]
pub(crate) fn opt_list_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_LIST_REUSE", "command-list reset/recycle fast path")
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

#[inline]
pub(crate) fn draw_scratch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_DRAW_SCRATCH", "reuse draw scratch and held copy slots")
}

#[inline]
pub(crate) fn shadow_rcu() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_SHADOW_RCU", "lock-free RCU flat snapshot for shadow buffer lookups")
}

#[inline]
pub(crate) fn bind_elision() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_BIND_ELISION", "zero-swap standing table peek in draw stage_lists")
}

#[inline]
pub(crate) fn shape_hash_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_SHAPE_HASH", "parallel 4-lane u64 folding for descriptor shape hashing")
}

#[inline]
pub(crate) fn safecopy_avx2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_SAFECOPY_AVX2", "128B unrolled AVX2 safecopy")
}

#[inline]
pub(crate) fn heapfeed_coalesce() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_HEAPFEED_COALESCE", "heapfeed 2KB/1MB gap coalescing")
}

#[inline]
pub(crate) fn byteview_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_BYTEVIEW_CACHE", "draw byte_views SRV cache")
}

#[inline]
pub(crate) fn draw_fastpath() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_DRAW_FASTPATH", "draw/stage/host fast paths")
}

#[inline]
pub(crate) fn lockfree_hot() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_LOCKFREE_HOT", "lock-free heap/resource and zero-syscall RT/BVH hot paths")
}

#[inline]
pub(crate) fn rt_compact() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_RT_COMPACT", "DXR ray-tracing acceleration structure compaction")
}

#[inline]
pub(crate) fn coalesce_sends() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_COALESCE_SENDS", "coalesce submissions and O(1) wave-batched mips_send")
}
