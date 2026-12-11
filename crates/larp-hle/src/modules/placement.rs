//! Which of the host's processors the title runs on.
//!
//! The console is uniform: eight cores of one kind with two hardware
//! threads each, seven of them the title's, which are the fourteen
//! processors its masks count. The title places its threads by those
//! numbers with `SetThreadGroupAffinity`, its only placement call (the five
//! recording threads share 8 to 12). On the console that only keeps groups
//! of threads apart; it says nothing about which of a host's cores are the
//! better ones, and a host has kinds: cores with a larger shared cache, or
//! cores of a faster class.
//!
//! `LARP_CORES` says what is done:
//! - `hybrid`: on mixed efficiency classes, main, frame, submit, present and
//!   draw/dispatch recording threads use the fastest class. A request limited
//!   to console processors 8–12 also identifies a recording thread.
//! - `fast`, the default: the threads that run the title are bound to the
//!   host's better cores ([`better`]), with the layer's threads that do a
//!   frame's work beside them, and the title's masks are not passed on: the
//!   host's scheduler spreads those threads over those cores. Every other
//!   thread runs on all the processors the process was started with, so
//!   that compiles and writes do not take processors from the title's
//!   threads while the others idle: the layer's pipeline workers, its
//!   writers and watchers, the emulated console units (storage, XMA), and
//!   the host libraries' threads (the host D3D12's, the card driver's, the
//!   host's thread pool). The process itself is not bound: a thread's mask
//!   must lie inside its process's. A new thread starts with its process's
//!   mask, not its creator's (on Windows; Wine's server does the same), so
//!   each thread is bound by itself, before it runs anything of its own:
//!   - the title's main thread first thing (`spawn_main`'s start, [`title_thread`]);
//!   - every thread a title image creates: the title's `CreateThread` is
//!     this module's, which creates it suspended and binds it ([`CreateThread`]);
//!   - the layer's threads that run title code (the task queues' workers,
//!     delayed deliveries and completions, input callbacks, suspend
//!     routines) as each starts ([`title_thread`]);
//!   - the layer's frame threads as each starts (`larp_gpu::on_frame_thread`).
//!
//!   A mask a title image gives a thread with `SetThreadAffinityMask` (the
//!   video library's, for its own threads: one console processor) is not
//!   passed on either ([`SetThreadAffinityMask`]): it would take the thread
//!   off those cores, or put it on one processor of them.
//!
//!   A thread the card driver starts from the host's own side under Proton
//!   is not a Windows thread: it takes its creator's mask (Linux), which is
//!   all of the process's processors unless a bound thread created it. A host
//!   whose cores are all alike to the process binds nothing.
//! - `title`: the process is not bound, and a mask of console processors is
//!   translated: each console processor is one host core, taken in the
//!   host's order, and the thread may run on every hardware thread of the
//!   cores its mask names. (The call as it was put the five recording
//!   threads on two cores and a half on Windows, which numbers a core's two
//!   hardware threads next to each other: the other hardware thread of a
//!   recording thread's core busy for 76 to 84% of its running time, kernel
//!   traces.) A host that cannot give each console processor
//!   a core of its own gets no placement.
//! - `free`: nothing is bound and no mask is passed on.
#![allow(non_snake_case)]
// Title code calls this through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

use crate::modules::files::host;
use crate::{HleModule, hle_export};

/// `GROUP_AFFINITY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

/// Processors the console gives a title, numbered from 0.
const CONSOLE_PROCESSORS: usize = 14;

/// Why the host has no core for each console processor.
#[derive(Clone, Copy)]
enum NoCores {
    /// The host would not describe its cores.
    NotTold,
    /// Its processors are in more than one group: a thread's mask names
    /// processors of one group only.
    Groups,
    /// It has this many cores of its fastest kind, fewer than the console
    /// has processors.
    Few(usize),
}

/// The host's cores of its fastest kind in the host's order, as the mask of
/// each core's processors: the first [`CONSOLE_PROCESSORS`] of them, one
/// for each console processor.
fn cores() -> &'static Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    static CORES: OnceLock<Result<[u64; CONSOLE_PROCESSORS], NoCores>> = OnceLock::new();
    CORES.get_or_init(|| {
        let cores = host_cores();
        match &cores {
            Ok(cores) => tracing::info!(
                "thread placement: a console processor is a host core; console processors 0 to {} are the host's \
                 processors {}",
                CONSOLE_PROCESSORS - 1,
                cores.iter().map(|&core| listed(core)).collect::<Vec<_>>().join(", ")
            ),
            Err(why) => tracing::info!(
                "thread placement: the host has no core for each of the console's {CONSOLE_PROCESSORS} processors \
                 ({}); the title's placement of its threads is not passed on",
                match why {
                    NoCores::NotTold => "it would not describe its cores".to_owned(),
                    NoCores::Groups => "its processors are in more than one group".to_owned(),
                    NoCores::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                }
            ),
        }
        cores
    })
}

/// `RelationProcessorCore`.
const CORE: u32 = 0;
/// `RelationCache`.
const CACHE: u32 = 2;

/// The host's description of itself by `relation`
/// (`GetLogicalProcessorInformationEx`): of each entry, its bytes.
fn described(relation: u32) -> Option<Vec<Vec<u8>>> {
    let describe = host!("kernel32.dll", "GetLogicalProcessorInformationEx": extern "system" fn(u32, *mut u8, *mut u32) -> i32);
    let mut len = 0u32;
    describe(relation, std::ptr::null_mut(), &mut len);
    // (In 8-byte words: the entries hold 8-byte masks.)
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || describe(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
        return None;
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = word(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if word(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

/// The `n` bytes of `bytes` at `at` as a number.
fn word(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
}

/// The host's cores: of each, its efficiency class and its processors.
fn classed_cores() -> Result<Vec<(u8, u64)>, NoCores> {
    /// A `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` of a core with one group:
    /// relationship and size, flags, efficiency class, 20 reserved bytes,
    /// the group count at 30, the group's mask at 32 and its number at 40.
    const ENTRY: usize = 48;
    let mut found = Vec::new();
    for entry in described(CORE).ok_or(NoCores::NotTold)? {
        if entry.len() < ENTRY {
            return Err(NoCores::NotTold);
        }
        if word(&entry, 30, 2) != 1 || word(&entry, 40, 2) != 0 {
            return Err(NoCores::Groups);
        }
        found.push((entry[9], word(&entry, 32, 8)));
    }
    Ok(found)
}

/// The host's better cores, as a mask of their processors: of its cores of
/// the fastest class, those under the largest third-level cache where the
/// sizes of those caches differ (a processor with the stacked cache on one
/// half of its cores), else all of that class. `None` where the host does
/// not describe its cores or has several processor groups.
fn better() -> Option<u64> {
    /// A cache's entry: its level at 8, its size at 12, its processors'
    /// mask at 40 and their group at 48.
    const ENTRY: usize = 56;
    let cores = classed_cores().ok()?;
    let fastest = cores.iter().map(|core| core.0).max()?;
    let fast = cores.iter().filter(|core| core.0 == fastest).fold(0, |all, core| all | core.1);
    // (size, the processors under it) of each third-level cache over them.
    let caches: Vec<(u64, u64)> = described(CACHE)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.len() >= ENTRY && entry[8] == 3 && word(entry, 48, 2) == 0)
        .map(|entry| (word(entry, 12, 4), word(entry, 40, 8)))
        .filter(|cache| cache.1 & fast != 0)
        .collect();
    let largest = caches.iter().map(|cache| cache.0).max();
    let under = caches.iter().filter(|cache| Some(cache.0) == largest).fold(0, |all, cache| all | cache.1);
    Some(if under & fast != 0 { under & fast } else { fast })
}

/// What `LARP_CORES` asks for (the module's text).
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Hybrid,
    Fast,
    Title,
    Free,
}

fn configured(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("title") => Mode::Title,
        Some("free" | "0" | "off") => Mode::Free,
        Some("fast") | None => Mode::Fast,
        Some("hybrid") => Mode::Hybrid,
        Some(other) => {
            tracing::warn!("thread placement: unknown LARP_CORES={other}; fast is used");
            Mode::Fast
        }
    }
}

/// The mode, read when first asked ([`start`]).
fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = configured(std::env::var("LARP_CORES").ok().as_deref());
        if mode == Mode::Free {
            tracing::info!("thread placement: LARP_CORES=free; nothing is bound");
        }
        mode
    })
}

/// Installs the frame-thread callback before any title code runs.
pub fn start() {
    if bound_to().is_some() {
        if mode() == Mode::Hybrid {
            larp_gpu::on_gpu_work_thread(pin_current);
        } else {
            larp_gpu::on_frame_thread(frame_thread);
        }
        #[cfg(feature = "diagnostics")]
        if mode() == Mode::Fast { larp_gpu::on_report(report); }
    }
}

/// The process-allowed processors for a role that requires binding.
fn bound_to() -> Option<usize> {
    static BOUND: OnceLock<Option<usize>> = OnceLock::new();
    *BOUND.get_or_init(|| match mode() {
        Mode::Fast => chosen(),
        Mode::Hybrid => hybrid().map(|(p, _)| p),
        _ => None,
    })
}

fn process_mask() -> Option<usize> {
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    if get(process, &mut allowed, &mut system) == 0 {
        tracing::warn!("thread placement: the host would not say the process's processors; nothing is bound");
        return None;
    }
    Some(allowed)
}

fn tiers(cores: &[(u8, u64)], allowed: usize) -> Option<(usize, usize)> {
    let fastest = cores.iter().map(|c| c.0).max()?;
    let (mut p, mut e) = (0, 0);
    for &(class, mask) in cores {
        let tier = if class == fastest { &mut p } else { &mut e };
        *tier |= mask as usize & allowed;
    }
    (p != 0 && e != 0 && p & e == 0 && p | e == allowed).then_some((p, e))
}

fn hybrid() -> Option<(usize, usize)> {
    static MASKS: OnceLock<Option<(usize, usize)>> = OnceLock::new();
    *MASKS.get_or_init(|| {
        let masks = classed_cores().ok().and_then(|cores| tiers(&cores, process_mask()?));
        if let Some((p, e)) = masks {
            tracing::info!("thread placement: hybrid P={p:#x} E={e:#x}; main/frame/submit/present/recording use P, other title threads use {:#x}", p | e);
        } else {
            tracing::info!("thread placement: hybrid needs two available efficiency classes in group 0; nothing is bound");
        }
        masks
    })
}

fn chosen() -> Option<usize> {
    let allowed = process_mask()?;
    let Some(better) = better() else {
        tracing::info!("thread placement: the host does not describe its cores in one group; nothing is bound");
        return None;
    };
    // (Inside what the process was started with.)
    let wanted = better & allowed as u64;
    if wanted == 0 || wanted == allowed as u64 {
        tracing::info!(
            processors = listed(allowed as u64),
            "thread placement: the host's cores are all alike to the process; nothing is bound"
        );
        return None;
    }
    tracing::info!(
        bound = listed(wanted),
        free = listed(allowed as u64),
        "thread placement: the title's threads and the layer's frame threads are bound to the host's better cores \
         as each starts; every other thread (pipeline compiles, the layer's writers, storage and XMA, the host \
         libraries' threads) runs on all of the process's processors"
    );
    Some(wanted as usize)
}

/// Whose a bound thread is.
#[derive(Clone, Copy)]
enum Side {
    Title,
    Layer,
}

/// Threads bound so far: the title's, the layer's frame threads; and binds
/// the host refused.
static BOUND_THREADS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Binds `thread` to [`bound_to`]'s processors, if any.
fn bind(thread: *mut c_void, side: Side) {
    let Some(mask) = bound_to() else { return };
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if set(thread, mask) == 0 {
        if BOUND_THREADS[2].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "thread placement: the host refused to bind a thread; it runs on all of the process's processors"
            );
        }
        return;
    }
    BOUND_THREADS[side as usize].fetch_add(1, Relaxed);
}

fn current_thread() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentThread": extern "system" fn() -> *mut c_void)()
}

/// MXCSR flush-to-zero (results) and denormals-are-zero (inputs) bits
/// (ported from skuza-oss/vodka, GPL-3.0, commit 43d60e81).
#[cfg(target_arch = "x86_64")]
const FTZ_DAZ: u32 = 0x8000 | 0x0040;

fn flush_denormals() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let opt = std::env::var_os("LARP_OPT_LOCKFREE_HOT")
            .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"));
        let keep = std::env::var("LARP_DENORMALS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("keep"));
        let on = opt && !keep;
        tracing::info!(
            on,
            "audio/title threads: MXCSR FTZ+DAZ denormal flush (LARP_OPT_LOCKFREE_HOT, LARP_DENORMALS=keep to disable)"
        );
        on
    })
}

/// Enables the console's denormal handling (FTZ+DAZ) on the calling thread to
/// avoid slow subnormal arithmetic in audio mixers, DSP convolution, and XMA/Opus.
pub(crate) fn console_float_mode() {
    if !flush_denormals() {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        let mut csr = 0u32;
        // SAFETY: reads and writes this thread's SSE control word; only FTZ+DAZ bits change.
        unsafe {
            std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut csr, options(nostack));
            csr |= FTZ_DAZ;
            std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const csr, options(nostack));
        }
    }
}

/// Raises the current audio/DSP thread priority to `THREAD_PRIORITY_HIGHEST`
/// (never downgrading `THREAD_PRIORITY_TIME_CRITICAL`) so heavy render/streaming
/// threads cannot preempt audio decode/convolution and cause crackling while
/// keeping `LARP_HYBRID_BG_E` E-core placement intact (ported from
/// skuza-oss/vodka, GPL-3.0, commit f57e5a41).
pub(crate) fn raise_audio_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    let on = std::env::var_os("LARP_OPT_COALESCE_SENDS")
        .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"));
    if !on {
        return;
    }
    // SAFETY: pseudo handle for the calling thread.
    unsafe {
        let cur = GetThreadPriority(GetCurrentThread());
        if cur < THREAD_PRIORITY_HIGHEST {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
    }
}

/// Binds the calling thread, one that runs title code, where the title's
/// threads run (the module's text). Called first by such a thread.
pub fn title_thread() {
    console_float_mode();
    if mode() == Mode::Fast {
        bind(current_thread(), Side::Title);
    }
}

pub fn main_thread() {
    console_float_mode();
    if mode() == Mode::Hybrid {
        pin_current("title main");
    } else {
        bind(current_thread(), Side::Title);
    }
}

fn hybrid_bg_e() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_HYBRID_BG_E")
            .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"));
        tracing::info!(on, "perf: bind hybrid background/audio threads to E cores (LARP_HYBRID_BG_E)");
        on
    })
}

/// In `Mode::Hybrid`, binds a non-critical background or audio thread strictly
/// to E cores (`E` mask) so heavy audio/DSP/XMA/Opus/DirectStorage work does
/// not preempt or pollute L2 cache on P cores reserved for main/submit/recording.
/// Never overrides a thread already pinned to P cores in `PINNED_IDS`.
pub fn background_thread(role: &'static str) {
    if mode() != Mode::Hybrid || !hybrid_bg_e() {
        return;
    }
    let Some((_, e)) = hybrid() else { return };
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use windows_sys::Win32::System::Threading::{GetThreadId, WaitForSingleObject};

    let thread = current_thread();
    let id = unsafe { GetThreadId(thread) };
    {
        let mut live = PINNED_IDS.lock().unwrap_or_else(|e| e.into_inner());
        live.retain(|(_, handle)| unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) == WAIT_TIMEOUT });
        if id != 0 && live.iter().any(|(tid, _)| *tid == id) {
            // Already a critical P-core thread; leave it on P cores.
            return;
        }
    }
    let target = GroupAffinity { mask: e, group: 0, reserved: [0; 3] };
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    let done = set(thread, &target, std::ptr::null_mut());
    if done == 0 {
        tracing::warn!(id, role, error = %std::io::Error::last_os_error(), "thread placement: hybrid E-core bind refused");
    } else {
        tracing::info!(id, role, "thread placement: background thread bound to E={e:#x}");
    }
}

fn pin_current(role: &'static str) {
    if let Some((p, _)) = hybrid() {
        let asked = GroupAffinity { mask: p, group: 0, reserved: [0; 3] };
        hybrid_affinity(current_thread(), asked, std::ptr::null_mut(), Some(role), p);
    }
}

// Keep a waitable reference to the actual thread. A numeric ID alone can be
// recycled after exit. Only affinity requests and first GPU use touch this lock.
static PINNED_IDS: Mutex<Vec<(u32, OwnedHandle)>> = Mutex::new(Vec::new());

fn hybrid_affinity(
    thread: *mut c_void, asked: GroupAffinity, previous: *mut GroupAffinity,
    role: Option<&'static str>, p: usize,
) -> i32 {
    use windows_sys::Win32::Foundation::{DuplicateHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetThreadId,
        THREAD_SYNCHRONIZE, WaitForSingleObject};

    let mut live = PINNED_IDS.lock().unwrap_or_else(|e| e.into_inner());
    live.retain(|(_, handle)| unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) == WAIT_TIMEOUT });
    let id = unsafe { GetThreadId(thread) };
    let known = id != 0 && live.iter().any(|(tid, _)| *tid == id);
    if !known && role.is_none() {
        // An ordinary thread already has the process mask. Leaving it alone
        // also protects an already pinned thread passed via a restricted handle.
        return previous_affinity(thread, previous);
    }
    let target = GroupAffinity { mask: p, ..asked };
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    let done = set(thread, &target, previous);
    if done == 0 {
        if BOUND_THREADS[2].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(id, error = %std::io::Error::last_os_error(), "thread placement: hybrid bind refused");
        }
    } else if !known {
        let process = unsafe { GetCurrentProcess() };
        let mut handle = std::ptr::null_mut();
        if id != 0 && unsafe { DuplicateHandle(process, thread, process, &mut handle, THREAD_SYNCHRONIZE, 0, 0) } != 0 {
            // SAFETY: DuplicateHandle returned a new handle owned by this process.
            live.push((id, unsafe { OwnedHandle::from_raw_handle(handle) }));
            tracing::info!(id, role, live = live.len(), "thread placement: critical thread bound to P={p:#x}");
        }
    }
    done
}

fn previous_affinity(thread: *mut c_void, previous: *mut GroupAffinity) -> i32 {
    if previous.is_null() { return 1; }
    let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
    get(thread, previous)
}

/// [`title_thread`] for a thread of the layer's that does a frame's work
/// (`larp_gpu::on_frame_thread`).
fn frame_thread() {
    bind(current_thread(), Side::Layer);
}

/// The report's line, when threads were bound since the last one.
#[cfg(feature = "diagnostics")]
fn report() {
    static SAID: Mutex<[u64; 3]> = Mutex::new([0; 3]);
    let now: [u64; 3] = std::array::from_fn(|i| BOUND_THREADS[i].load(Relaxed));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if *said == now {
        return;
    }
    *said = now;
    tracing::debug!(
        "thread placement: bound to the better cores so far: {} title threads, {} of the layer's frame threads; \
         {} binds refused",
        now[0],
        now[1],
        now[2]
    );
}

/// `CREATE_SUSPENDED`.
const CREATE_SUSPENDED: u32 = 4;

/// A title image's new thread, bound where the title's threads run (the
/// module's text) before it runs: created suspended, bound, then let go
/// unless the title asked for it suspended.
pub extern "system" fn CreateThread(
    attributes: *const c_void,
    stack: usize,
    start: *const c_void,
    parameter: *mut c_void,
    flags: u32,
    id: *mut u32,
) -> *mut c_void {
    let create = host!("kernel32.dll", "CreateThread": extern "system" fn(*const c_void, usize, *const c_void, *mut c_void, u32, *mut u32) -> *mut c_void);
    if mode() != Mode::Fast || bound_to().is_none() {
        return create(attributes, stack, start, parameter, flags, id);
    }
    let thread = create(attributes, stack, start, parameter, flags | CREATE_SUSPENDED, id);
    if thread.is_null() {
        return thread;
    }
    bind(thread, Side::Title);
    if flags & CREATE_SUSPENDED == 0 {
        host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
    }
    thread
}

/// A title image's mask for a thread: in [`Mode::Fast`] not passed on (the
/// module's text; the answer is the mask the thread is taken to have, the
/// better cores); in the other modes the host's call as it is.
pub extern "system" fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize {
    static SAID: std::sync::Once = std::sync::Once::new();
    if mode() == Mode::Hybrid {
        let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
        let mut current = GroupAffinity { mask: 0, group: 0, reserved: [0; 3] };
        return if get(thread, &mut current) != 0 { current.mask } else { 0 };
    }
    match bound_to() {
        Some(bound) => {
            SAID.call_once(|| {
                tracing::debug!(
                    asked = listed(mask as u64),
                    "thread placement: a title image places a thread with SetThreadAffinityMask; not passed on"
                )
            });
            bound
        }
        None => host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize)(thread, mask),
    }
}

fn host_cores() -> Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    // (efficiency class, the core's processors)
    let found = classed_cores()?;
    // On a host with two kinds of core, the faster kind (the higher class).
    let fastest = found.iter().map(|core| core.0).max().ok_or(NoCores::NotTold)?;
    let mut masks: Vec<u64> = found.iter().filter(|core| core.0 == fastest && core.1 != 0).map(|core| core.1).collect();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() < CONSOLE_PROCESSORS {
        return Err(NoCores::Few(masks.len()));
    }
    Ok(std::array::from_fn(|k| masks[k]))
}

/// The processors of `mask` as text: "8-12", "0-7, 13".
fn listed(mask: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut n = 0;
    while n < 64 {
        if mask >> n & 1 == 0 {
            n += 1;
            continue;
        }
        let first = n;
        while n < 64 && mask >> n & 1 == 1 {
            n += 1;
        }
        out.push(if n - 1 == first { format!("{first}") } else { format!("{first}-{}", n - 1) });
    }
    out.join(", ")
}

/// What the layer does with a mask the title places a thread with, in
/// [`Mode::Title`].
enum Placed {
    /// A mask of console processors: these host processors.
    Host(u64),
    /// A mask of console processors on a host with no core for each: the
    /// thread is not placed.
    Dropped,
    /// Not console processors (no processor, or one past the console's:
    /// the title's mask of "all", which it makes from the host's own
    /// count): to the host as it is.
    AsItIs,
}

fn recording_mask(mask: usize) -> bool {
    const RECORDING: usize = 0b1_1111 << 8;
    mask != 0 && mask & !RECORDING == 0
}

fn hybrid_recording_mask() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("LARP_HYBRID_RECORDING_MASK").is_some_and(|v| {
            v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true")
        })
    })
}

fn placed(mask: u64) -> Placed {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return Placed::AsItIs;
    }
    match cores() {
        Ok(cores) => Placed::Host(
            (0..CONSOLE_PROCESSORS).filter(|k| mask >> k & 1 == 1).fold(0, |host, k| host | cores[k]),
        ),
        Err(_) => Placed::Dropped,
    }
}

/// Says each mask of console processors the title places threads with once,
/// with what became of it.
fn said(mask: u64, host: Option<u64>, done: bool) {
    static SAID: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&mask) {
        return;
    }
    said.push(mask);
    match host {
        Some(host) => tracing::debug!(
            console = listed(mask),
            host = listed(host),
            accepted = done,
            "thread placement: the title places a thread on console processors; it runs on the host's"
        ),
        None => tracing::debug!(console = listed(mask), "thread placement: the title places a thread on console processors; not passed on"),
    }
}

/// The title's placement of a thread: not passed on, or translated from the
/// console's processors to the host's, by the mode (the module's text).
pub extern "system" fn SetThreadGroupAffinity(
    thread: *mut c_void,
    affinity: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    if affinity.is_null() {
        return set(thread, affinity, previous);
    }
    // SAFETY: the title passes a `GROUP_AFFINITY`.
    let asked = unsafe { affinity.read_unaligned() };
    let placed = match mode() {
        Mode::Title => placed(asked.mask as u64),
        Mode::Hybrid if asked.group == 0 && asked.mask != 0 => match hybrid() {
            Some((p, _)) => {
                let role = (hybrid_recording_mask() && recording_mask(asked.mask)).then_some("recording mask");
                return hybrid_affinity(thread, asked, previous, role, p);
            }
            None => Placed::Dropped,
        },
        _ => Placed::Dropped,
    };
    match placed {
        Placed::AsItIs => set(thread, affinity, previous),
        Placed::Host(mask) => {
            // (The group as the title has it: it reads the thread's own
            // first, and the cores are all of group 0.)
            let host = GroupAffinity { mask: mask as usize, ..asked };
            let done = set(thread, &host, previous);
            said(asked.mask as u64, Some(mask), done != 0);
            done
        }
        Placed::Dropped => {
            said(asked.mask as u64, None, true);
            previous_affinity(thread, previous)
        }
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "placement",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-processtopology-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![hle_export!(SetThreadGroupAffinity), hle_export!(SetThreadAffinityMask), hle_export!(CreateThread)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_is_the_default_and_hybrid_requires_an_explicit_request() {
        for value in [None, Some("unknown"), Some("fast")] {
            assert!(configured(value) == Mode::Fast);
        }
        assert!(configured(Some("hybrid")) == Mode::Hybrid);
    }

    #[test]
    fn hybrid_uses_both_available_classes() {
        let mut cores = Vec::new();
        cores.extend((0..6).map(|i| (2, 3 << (2 * i))));
        cores.extend((12..20).map(|i| (0, 1 << i)));
        assert_eq!(tiers(&cores, 0xfffff), Some((0xfff, 0xff000)));
        assert_eq!(tiers(&cores, 0x1001), Some((1, 0x1000)));
        assert_eq!(tiers(&cores, 0xfff), None);
        assert_eq!(tiers(&[(0, 1), (0, 2)], 3), None);
    }

    #[test]
    fn recording_requests_exclude_general_masks() {
        for bit in 8..=12 { assert!(recording_mask(1 << bit)); }
        assert!(recording_mask(0x1f00));
        for mask in [0, 1, 1 << 13, 0x3fff, usize::MAX] { assert!(!recording_mask(mask)); }
    }

    #[test]
    fn hybrid_keeps_real_critical_threads_on_p_cores() {
        if mode() != Mode::Hybrid { return; }
        let Some((p, e)) = hybrid() else { return };
        for role in ["ordinary", "recording mask", "title main", "layer frame", "submit", "present", "recording"] {
            std::thread::spawn(move || {
                let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
                let current = || {
                    let mut group = GroupAffinity { mask: 0, group: 0, reserved: [0; 3] };
                    assert_ne!(get(current_thread(), &mut group), 0);
                    group.mask
                };
                title_thread();
                assert_eq!(current(), p | e);
                let broad = GroupAffinity { mask: 0x3fff, group: 0, reserved: [0; 3] };
                match role {
                    "ordinary" => (),
                    "recording mask" => {
                        let asked = GroupAffinity { mask: 0x1f00, ..broad };
                        assert_ne!(SetThreadGroupAffinity(current_thread(), &asked, std::ptr::null_mut()), 0);
                    }
                    "title main" => main_thread(),
                    _ => pin_current(role),
                }
                let expected = if role == "ordinary" || (role == "recording mask" && !hybrid_recording_mask()) {
                    p | e
                } else {
                    p
                };
                assert_eq!(current(), expected);
                // Force the host mask wide, then ask from another thread. A stale
                // or missing registration would now leave the worker on E cores.
                let host_set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
                assert_eq!(host_set(current_thread(), p | e), expected);
                let handle = unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(current_thread()) }.try_clone_to_owned().unwrap();
                std::thread::spawn(move || {
                    let mut previous = broad;
                    assert_ne!(SetThreadGroupAffinity(handle.as_raw_handle(), &broad, &mut previous), 0);
                    assert_eq!(previous.mask, p | e);
                }).join().unwrap();
                assert_eq!(current(), expected, "{role}");
                eprintln!("{role}: affinity {expected:#x}");
            }).join().unwrap();
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn console_float_mode_enables_ftz_and_daz() {
        std::thread::spawn(|| {
            console_float_mode();
            let mut csr = 0u32;
            unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut csr, options(nostack)) };
            assert_eq!(csr & FTZ_DAZ, FTZ_DAZ);
        })
        .join()
        .unwrap();
    }
}
