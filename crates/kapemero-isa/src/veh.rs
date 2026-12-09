//! Lock-free Windows VEH bridge with full `XSTATE_AVX` (YMM0..YMM15) support,
//! zero-VirtualQuery mapped-code fetch, silent-trap dispatch (`UD2` -> `LZCNT`/`TZCNT`),
//! clean console-only passthrough, and 5-second hot-spot profiling.

use crate::emu::{CpuState, LiveMemory, emulate};
use crate::patcher::lookup_trap;
use crate::{classify_instruction, is_console_only};
use core::ffi::c_void;
use iced_x86::{Decoder, DecoderOptions};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_POINTERS, M128A};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
};

const EXCEPTION_ILLEGAL_INSTRUCTION: i32 = 0xC000_001D_u32 as i32;
const CONTEXT_XSTATE: u32 = 0x0010_0040;
const XSTATE_AVX: u32 = 2;
const XSTATE_MASK_AVX: u64 = 1u64 << XSTATE_AVX;

// Lock-free table of mapped executable ranges (eliminates VirtualQuery in VEH hot path).
const MAX_CODE_REGIONS: usize = 64;
static CODE_REGION_STARTS: [AtomicU64; MAX_CODE_REGIONS] = [const { AtomicU64::new(0) }; MAX_CODE_REGIONS];
static CODE_REGION_ENDS: [AtomicU64; MAX_CODE_REGIONS] = [const { AtomicU64::new(0) }; MAX_CODE_REGIONS];
static CODE_REGION_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Registers a committed executable range `[start, end)` for zero-syscall VEH fetch.
pub fn register_code_region(start: u64, end: u64) {
    if end <= start {
        return;
    }
    let idx = CODE_REGION_COUNT.fetch_add(1, Ordering::AcqRel);
    if idx < MAX_CODE_REGIONS {
        CODE_REGION_STARTS[idx].store(start, Ordering::Release);
        CODE_REGION_ENDS[idx].store(end, Ordering::Release);
    }
}

#[inline]
fn known_readable_len(rip: u64) -> Option<usize> {
    let count = CODE_REGION_COUNT.load(Ordering::Acquire).min(MAX_CODE_REGIONS);
    for i in 0..count {
        let start = CODE_REGION_STARTS[i].load(Ordering::Acquire);
        let end = CODE_REGION_ENDS[i].load(Ordering::Acquire);
        if rip >= start && rip < end {
            return Some((end - rip).min(15) as usize);
        }
    }
    None
}

type LocateXStateFeatureFn = unsafe extern "system" fn(*mut CONTEXT, u32, *mut u32) -> *mut c_void;
type GetXStateFeaturesMaskFn = unsafe extern "system" fn(*mut CONTEXT, *mut u64) -> i32;
type SetXStateFeaturesMaskFn = unsafe extern "system" fn(*mut CONTEXT, u64) -> i32;

struct XStateApi {
    locate: Option<LocateXStateFeatureFn>,
    get_mask: Option<GetXStateFeaturesMaskFn>,
    set_mask: Option<SetXStateFeaturesMaskFn>,
}

fn xstate_api() -> &'static XStateApi {
    static API: OnceLock<XStateApi> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: kernel32.dll is permanently loaded in every Win32 process.
        unsafe {
            let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
            if k32.is_null() {
                return XStateApi { locate: None, get_mask: None, set_mask: None };
            }
            let locate = GetProcAddress(k32, b"LocateXStateFeature\0".as_ptr())
                .map(|p| std::mem::transmute::<_, LocateXStateFeatureFn>(p));
            let get_mask = GetProcAddress(k32, b"GetXStateFeaturesMask\0".as_ptr())
                .map(|p| std::mem::transmute::<_, GetXStateFeaturesMaskFn>(p));
            let set_mask = GetProcAddress(k32, b"SetXStateFeaturesMask\0".as_ptr())
                .map(|p| std::mem::transmute::<_, SetXStateFeaturesMaskFn>(p));
            XStateApi { locate, get_mask, set_mask }
        }
    })
}

static EMULATED_TOTAL: AtomicU64 = AtomicU64::new(0);
static TRAPPED_SILENT_TOTAL: AtomicU64 = AtomicU64::new(0);
static UNHANDLED_TOTAL: AtomicU64 = AtomicU64::new(0);
static HOT_RIPS: OnceLock<Mutex<HashMap<u64, u64>>> = OnceLock::new();

pub fn stats_snapshot() -> (u64, u64, u64) {
    (
        EMULATED_TOTAL.load(Ordering::Relaxed),
        TRAPPED_SILENT_TOTAL.load(Ordering::Relaxed),
        UNHANDLED_TOTAL.load(Ordering::Relaxed),
    )
}

fn start_profiler_thread() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("kapemero-isa-prof".to_owned())
            .spawn(|| loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let (emulated, silent, unhandled) = stats_snapshot();
                let mut top: Vec<(u64, u64)> = HOT_RIPS
                    .get()
                    .and_then(|m| m.lock().ok())
                    .map(|g| g.iter().map(|(&k, &v)| (k, v)).collect())
                    .unwrap_or_default();
                top.sort_unstable_by(|a, b| b.1.cmp(&a.1));
                top.truncate(8);
                let hot_str: Vec<String> = top
                    .into_iter()
                    .map(|(rip, cnt)| format!("{rip:#x}:{cnt}"))
                    .collect();
                tracing::info!(
                    emulated,
                    silent_traps = silent,
                    unhandled,
                    traps_installed = crate::patcher::trap_count(),
                    top_rips = %hot_str.join(", "),
                    "kapemero-isa: 5s telemetry"
                );
            });
    });
}

fn record_hot_rip(rip: u64) {
    if !profile_enabled() {
        return;
    }
    start_profiler_thread();
    static SAMPLE_CTR: AtomicU64 = AtomicU64::new(0);
    if (SAMPLE_CTR.fetch_add(1, Ordering::Relaxed) & 63) != 0 {
        return;
    }
    let map = HOT_RIPS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.try_lock() {
        *guard.entry(rip).or_insert(0) += 64;
    }
}

fn profile_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("VICTORY_ISA_PROFILE").is_some_and(|v| v == "1")
    })
}

pub fn bridge_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if let Some(v) = std::env::var_os("VICTORY_SANDYBRIDGE_BRIDGE") {
            return v != "0";
        }
        #[cfg(target_arch = "x86_64")]
        let lacks_avx2 = !std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let lacks_avx2 = false;
        lacks_avx2 && std::env::var_os("VICTORY_SKIP_CPU_CHECK").is_some_and(|v| v == "1")
    })
}

/// Fetches up to 15 instruction bytes starting at `rip` with ZERO syscalls for
/// all registered PE code sections, falling back to `VirtualQuery` only on
/// unknown cross-page addresses.
unsafe fn fetch_instruction_bytes(rip: u64) -> ([u8; 15], usize) {
    let n = if let Some(known) = known_readable_len(rip) {
        known
    } else {
        let addr = rip as usize;
        let room = 0x1000 - (addr & 0xFFF);
        if room >= 15 {
            15
        } else {
            let next_page = (addr & !0xFFF).wrapping_add(0x1000);
            let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let ok = unsafe {
                VirtualQuery(
                    next_page as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if ok != 0
                && mbi.State == MEM_COMMIT
                && (mbi.Protect & (PAGE_NOACCESS | PAGE_GUARD)) == 0
            {
                15
            } else {
                room
            }
        }
    };
    let mut buf = [0u8; 15];
    // SAFETY: faulting bytes are readable in registered code section or verified page.
    unsafe {
        std::ptr::copy_nonoverlapping(rip as *const u8, buf.as_mut_ptr(), n);
    }
    (buf, n)
}

unsafe fn load_cpu_state(ctx: *mut CONTEXT) -> (CpuState, bool, u64) {
    let c = unsafe { &*ctx };
    let mut st = CpuState {
        gpr: [
            c.Rax, c.Rcx, c.Rdx, c.Rbx, c.Rsp, c.Rbp, c.Rsi, c.Rdi,
            c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15,
        ],
        rip: c.Rip,
        rflags: c.EFlags,
        mxcsr: unsafe { c.Anonymous.FltSave.MxCsr },
        ymm: [[0; 32]; 16],
        ymm_dirty: 0,
    };

    let xmms = unsafe { &c.Anonymous.FltSave.XmmRegisters };
    for (i, reg) in xmms.iter().enumerate() {
        st.ymm[i][0..8].copy_from_slice(&reg.Low.to_le_bytes());
        st.ymm[i][8..16].copy_from_slice(&(reg.High as u64).to_le_bytes());
    }

    let mut avx_active = false;
    let mut mask: u64 = 0;
    if (c.ContextFlags & CONTEXT_XSTATE) == CONTEXT_XSTATE {
        let api = xstate_api();
        if let (Some(get_mask), Some(locate)) = (api.get_mask, api.locate) {
            if unsafe { get_mask(ctx, &mut mask) } != 0 && (mask & XSTATE_MASK_AVX) != 0 {
                let mut len = 0u32;
                let ptr = unsafe { locate(ctx, XSTATE_AVX, &mut len) };
                if !ptr.is_null() && len >= 256 {
                    avx_active = true;
                    let ymm_h = unsafe { std::slice::from_raw_parts(ptr as *const M128A, 16) };
                    for (i, hi) in ymm_h.iter().enumerate() {
                        st.ymm[i][16..24].copy_from_slice(&hi.Low.to_le_bytes());
                        st.ymm[i][24..32].copy_from_slice(&(hi.High as u64).to_le_bytes());
                    }
                }
            }
        }
    }

    (st, avx_active, mask)
}

unsafe fn store_cpu_state(ctx: *mut CONTEXT, st: &CpuState, avx_active: bool, mask: u64) {
    let c = unsafe { &mut *ctx };
    c.Rax = st.gpr[0];
    c.Rcx = st.gpr[1];
    c.Rdx = st.gpr[2];
    c.Rbx = st.gpr[3];
    c.Rsp = st.gpr[4];
    c.Rbp = st.gpr[5];
    c.Rsi = st.gpr[6];
    c.Rdi = st.gpr[7];
    c.R8 = st.gpr[8];
    c.R9 = st.gpr[9];
    c.R10 = st.gpr[10];
    c.R11 = st.gpr[11];
    c.R12 = st.gpr[12];
    c.R13 = st.gpr[13];
    c.R14 = st.gpr[14];
    c.R15 = st.gpr[15];
    c.Rip = st.rip;
    c.EFlags = st.rflags;

    if st.ymm_dirty == 0 {
        return;
    }

    let xmms = unsafe { &mut c.Anonymous.FltSave.XmmRegisters };
    let mut need_upper_write = false;
    for i in 0..16 {
        if (st.ymm_dirty & (1u16 << i)) != 0 {
            let lo = u64::from_le_bytes(st.ymm[i][0..8].try_into().unwrap());
            let hi = u64::from_le_bytes(st.ymm[i][8..16].try_into().unwrap()) as i64;
            xmms[i] = M128A { Low: lo, High: hi };
            if avx_active || st.ymm[i][16..32].iter().any(|&b| b != 0) {
                need_upper_write = true;
            }
        }
    }

    if need_upper_write && (c.ContextFlags & CONTEXT_XSTATE) == CONTEXT_XSTATE {
        let api = xstate_api();
        if let Some(locate) = api.locate {
            let mut initialized_fresh = false;
            if !avx_active {
                if let Some(set_mask) = api.set_mask {
                    if unsafe { set_mask(ctx, mask | XSTATE_MASK_AVX) } != 0 {
                        initialized_fresh = true;
                    }
                }
            }
            let mut len = 0u32;
            let ptr = unsafe { locate(ctx, XSTATE_AVX, &mut len) };
            if !ptr.is_null() && len >= 256 {
                let ymm_h = unsafe { std::slice::from_raw_parts_mut(ptr as *mut M128A, 16) };
                if initialized_fresh {
                    for slot in ymm_h.iter_mut() {
                        *slot = M128A { Low: 0, High: 0 };
                    }
                }
                for i in 0..16 {
                    if (st.ymm_dirty & (1u16 << i)) != 0 {
                        let lo = u64::from_le_bytes(st.ymm[i][16..24].try_into().unwrap());
                        let hi = u64::from_le_bytes(st.ymm[i][24..32].try_into().unwrap()) as i64;
                        ymm_h[i] = M128A { Low: lo, High: hi };
                    }
                }
            }
        }
    }
}

/// Primary VEH entry point on Sandy Bridge. Runs BEFORE `console_insn::emulate`
/// so its 8-slot `VirtualQuery` cache never thrashes on AVX2/FMA/BMI loops.
///
/// # Safety
/// `info` must be a valid `EXCEPTION_POINTERS` passed by Windows.
pub unsafe fn emulate_exception(info: *mut EXCEPTION_POINTERS) -> bool {
    if !bridge_enabled() {
        return false;
    }
    let (record, ctx) = unsafe { (&*(*info).ExceptionRecord, (*info).ContextRecord) };
    if record.ExceptionCode != EXCEPTION_ILLEGAL_INSTRUCTION {
        return false;
    }

    let rip = unsafe { (*ctx).Rip };
    let (code_buf, code_len, is_silent_trap) = if let Some(trap) = lookup_trap(rip) {
        (trap.orig, usize::from(trap.len), true)
    } else {
        let (buf, n) = unsafe { fetch_instruction_bytes(rip) };
        (buf, n, false)
    };

    let mut dec = Decoder::with_ip(64, &code_buf[..code_len], rip, DecoderOptions::NONE);
    let instr = dec.decode();
    if instr.is_invalid() {
        return false;
    }

    // Clean passthrough for console-only ops (CLZERO/CLWB/SSE4a/MWAITX/RDPRU)
    // and real UD2 / concurrently-patched instructions handled by console_insn.
    if !is_silent_trap && (is_console_only(instr.mnemonic()) || classify_instruction(&instr).is_none()) {
        return false;
    }

    let (mut st, avx_active, mask) = unsafe { load_cpu_state(ctx) };
    let mut mem = LiveMemory;
    if emulate(&mut st, &instr, &mut mem) {
        unsafe { store_cpu_state(ctx, &st, avx_active, mask) };
        EMULATED_TOTAL.fetch_add(1, Ordering::Relaxed);
        if is_silent_trap {
            TRAPPED_SILENT_TOTAL.fetch_add(1, Ordering::Relaxed);
        }
        record_hot_rip(rip);
        return true;
    }

    let misses = UNHANDLED_TOTAL.fetch_add(1, Ordering::Relaxed) + 1;
    if misses <= 32 {
        let hex: Vec<String> = code_buf[..instr.len().min(code_len)]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        tracing::warn!(
            rip = format_args!("{rip:#x}"),
            insn = crate::format_instruction(&instr),
            bytes = %hex.join(" "),
            "kapemero-isa: unhandled illegal instruction on Sandy Bridge"
        );
    }
    false
}