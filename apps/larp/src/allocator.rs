use mimalloc::MiMalloc;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::OnceLock;
use windows_sys::Win32::System::Environment::GetEnvironmentVariableA;

pub(super) struct Allocator;

fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        // Called even before main. Reading into a stack buffer avoids recursively
        // allocating through this allocator while it selects its backend.
        let mut buf = [0; 4];
        let n = unsafe {
            GetEnvironmentVariableA(c"LARP_MIMALLOC".as_ptr().cast(), buf.as_mut_ptr(), 4)
        };
        !(n == 1 && buf[0] == b'0' || n == 3 && buf[..3].eq_ignore_ascii_case(b"off"))
    })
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
