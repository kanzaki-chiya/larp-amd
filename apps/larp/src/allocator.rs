use mimalloc::MiMalloc;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::OnceLock;
use windows_sys::Win32::System::Environment::GetEnvironmentVariableA;

pub(super) struct Allocator;

// Called before main. Both switches must be read without allocating.
fn default_on(name: &std::ffi::CStr) -> bool {
    let mut buf = [0; 4];
    let n = unsafe { GetEnvironmentVariableA(name.as_ptr().cast(), buf.as_mut_ptr(), 4) };
    !(n == 1 && buf[0] == b'0' || n == 3 && buf[..3].eq_ignore_ascii_case(b"off"))
}

fn legacy_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| default_on(c"LARP_MIMALLOC"))
}

#[inline(always)]
fn enabled() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static MODE: AtomicU8 = AtomicU8::new(0);
    match MODE.load(Relaxed) {
        1 => false,
        2 => true,
        3 => legacy_enabled(),
        _ => {
            static INIT: std::sync::Once = std::sync::Once::new();
            INIT.call_once(|| {
                let mode = if default_on(c"LARP_OPT_HOT_FLAGS") { 1 + u8::from(legacy_enabled()) } else { 3 };
                MODE.store(mode, Relaxed);
            });
            legacy_enabled()
        }
    }
}

// SAFETY: the immutable process-wide choice routes each pointer and layout
// to the same GlobalAlloc for its entire lifetime.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if enabled() {
                MiMalloc.alloc(layout)
            } else {
                System.alloc(layout)
            }
        }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if enabled() {
                MiMalloc.alloc_zeroed(layout)
            } else {
                System.alloc_zeroed(layout)
            }
        }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe {
            if enabled() {
                MiMalloc.realloc(p, layout, size)
            } else {
                System.realloc(p, layout, size)
            }
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe {
            if enabled() {
                MiMalloc.dealloc(p, layout)
            } else {
                System.dealloc(p, layout)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Memory::{
        MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_NOACCESS, VirtualQuery,
    };

    fn low_reservations() -> Vec<usize> {
        let mut bases = Vec::new();
        let mut at = 0usize;
        while at < 1usize << 32 {
            let mut region = MEMORY_BASIC_INFORMATION::default();
            assert_ne!(
                unsafe {
                    VirtualQuery(at as _, &mut region, size_of::<MEMORY_BASIC_INFORMATION>())
                },
                0
            );
            at = region.BaseAddress as usize + region.RegionSize;
            if region.State == MEM_RESERVE
                && region.AllocationProtect == PAGE_NOACCESS
                && region.RegionSize == 512 << 20
                && at <= 1usize << 32
            {
                bases.push(region.BaseAddress as usize);
            }
        }
        bases
    }

    #[test]
    fn allocator_allows_full_xmem_cushion() {
        let expected = std::env::var_os("LARP_MIMALLOC")
            .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"));
        assert_eq!(super::enabled(), expected);
        larp_core::logging::init();
        let before = low_reservations();
        larp_hle::modules::xmem::reserve_low4g_cushion();
        assert!(
            low_reservations().iter().any(|base| !before.contains(base)),
            "missing new 512 MiB reservation below 4 GiB"
        );
    }
}
