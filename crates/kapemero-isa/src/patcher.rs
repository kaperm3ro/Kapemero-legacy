//! Layer 1: Static in-place AVX2 -> AVX1 binary rewriter + UD2 trap injector
//! for silent Sandy Bridge bugs (`LZCNT` / `TZCNT`).
//!
//! Every in-place rewrite is round-trip verified by re-decoding with `iced-x86`
//! to guarantee identical length, identical operands, and Sandy Bridge legality.

use crate::{SandyBridgeIssue, classify_instruction, parse_sections};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind};
use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};

/// Original bytes of a silently-corrupting instruction (`LZCNT` / `TZCNT`)
/// replaced in memory by `0F 0B` (`UD2`) + `90` NOP padding.
#[derive(Debug, Clone, Copy)]
pub struct TrapSite {
    pub va: u64,
    pub len: u8,
    pub orig: [u8; 15],
}

#[derive(Debug, Default, Clone)]
pub struct RewriteStats {
    pub in_place_rewritten: u64,
    pub silent_trapped: u64,
    pub remaining_veh: u64,
    pub by_rule: BTreeMap<&'static str, u64>,
}

static TRAP_TABLE: OnceLock<RwLock<Vec<TrapSite>>> = OnceLock::new();

fn trap_table() -> &'static RwLock<Vec<TrapSite>> {
    TRAP_TABLE.get_or_init(|| RwLock::new(Vec::new()))
}

/// Inserts a sorted batch of trap sites for a mapped module.
pub fn register_traps(mut sites: Vec<TrapSite>) {
    if sites.is_empty() {
        return;
    }
    let mut guard = trap_table().write().unwrap_or_else(|e| e.into_inner());
    guard.append(&mut sites);
    guard.sort_unstable_by_key(|s| s.va);
    guard.dedup_by_key(|s| s.va);
}

/// O(log N) lookup of a trapped `LZCNT` / `TZCNT` site by faulting virtual address.
pub fn lookup_trap(va: u64) -> Option<TrapSite> {
    let guard = trap_table().read().unwrap_or_else(|e| e.into_inner());
    let idx = guard.binary_search_by_key(&va, |s| s.va).ok()?;
    Some(guard[idx])
}

/// Number of registered silent-bug trap sites across all loaded images.
pub fn trap_count() -> usize {
    trap_table().read().unwrap_or_else(|e| e.into_inner()).len()
}

/// Attempts a 100% semantically identical, same-length in-place AVX2 -> AVX1
/// rewrite of `raw` (length `instr.len()`). Returns `(rule_name, new_bytes)`.
pub fn try_inplace_avx2_to_avx1(
    instr: &Instruction,
    raw: &[u8],
) -> Option<(&'static str, [u8; 15], usize)> {
    let len = instr.len();
    if len < 4 || len > 15 || raw.len() < len {
        return None;
    }
    let mut buf = [0u8; 15];
    buf[..len].copy_from_slice(&raw[..len]);

    let (rule, expected_mnem, check_imm_zero) = match instr.mnemonic() {
        // 1. VEXTRACTI128 -> VEXTRACTF128 (VEX.256.66.0F3A.W0: 0x39 -> 0x19)
        Mnemonic::Vextracti128 if buf[0] == 0xC4 && buf[3] == 0x39 => {
            buf[3] = 0x19;
            ("vextracti128->vextractf128", Mnemonic::Vextractf128, false)
        }
        // 2. VINSERTI128 -> VINSERTF128 (VEX.256.66.0F3A.W0: 0x38 -> 0x18)
        Mnemonic::Vinserti128 if buf[0] == 0xC4 && buf[3] == 0x38 => {
            buf[3] = 0x18;
            ("vinserti128->vinsertf128", Mnemonic::Vinsertf128, false)
        }
        // 3. VBROADCASTI128 -> VBROADCASTF128 (VEX.256.66.0F38.W0: 0x5A -> 0x1A)
        Mnemonic::Vbroadcasti128 if buf[0] == 0xC4 && buf[3] == 0x5A => {
            buf[3] = 0x1A;
            ("vbroadcasti128->vbroadcastf128", Mnemonic::Vbroadcastf128, false)
        }
        // 4. VPBLENDD -> VBLENDPS (VEX.128/256.66.0F3A.W0: 0x02 -> 0x0C)
        Mnemonic::Vpblendd if buf[0] == 0xC4 && buf[3] == 0x02 => {
            buf[3] = 0x0C;
            ("vpblendd->vblendps", Mnemonic::Vblendps, false)
        }
        // 5. VPBROADCASTD xmm/ymm, m32 -> VBROADCASTSS xmm/ymm, m32 (AVX1!)
        Mnemonic::Vpbroadcastd
            if instr.op1_kind() == OpKind::Memory && buf[0] == 0xC4 && buf[3] == 0x58 =>
        {
            buf[3] = 0x18;
            ("vpbroadcastd[m]->vbroadcastss[m]", Mnemonic::Vbroadcastss, false)
        }
        // 6. VPBROADCASTQ ymm, m64 -> VBROADCASTSD ymm, m64 (AVX1!)
        Mnemonic::Vpbroadcastq
            if instr.op0_register().size() == 32
                && instr.op1_kind() == OpKind::Memory
                && buf[0] == 0xC4
                && buf[3] == 0x59 =>
        {
            buf[3] = 0x19;
            ("vpbroadcastq256[m]->vbroadcastsd[m]", Mnemonic::Vbroadcastsd, false)
        }
        // 7. VPBROADCASTQ xmm, xmm/m64 -> VMOVDDUP xmm, xmm/m64 (3-byte C4 keeps exact length & RIP disp)
        Mnemonic::Vpbroadcastq
            if instr.op0_register().size() == 16 && buf[0] == 0xC4 && buf[3] == 0x59 =>
        {
            buf[1] = (buf[1] & 0xE0) | 0x01; // map 0F38 -> 0F
            buf[2] = (buf[2] & 0xFC) | 0x03; // pp 66 -> F2
            buf[3] = 0x12; // VMOVDDUP
            ("vpbroadcastq128->vmovddup", Mnemonic::Vmovddup, false)
        }
        // 8. 256-bit bitwise VPXOR/VPOR/VPAND/VPANDN -> VXORPS/VORPS/VANDPS/VANDNPS
        Mnemonic::Vpxor | Mnemonic::Vpor | Mnemonic::Vpand | Mnemonic::Vpandn
            if instr.op0_register().size() == 32 =>
        {
            let (new_op, exp_m, name) = match instr.mnemonic() {
                Mnemonic::Vpxor => (0x57u8, Mnemonic::Vxorps, "vpxor256->vxorps256"),
                Mnemonic::Vpor => (0x56u8, Mnemonic::Vorps, "vpor256->vorps256"),
                Mnemonic::Vpand => (0x54u8, Mnemonic::Vandps, "vpand256->vandps256"),
                Mnemonic::Vpandn => (0x55u8, Mnemonic::Vandnps, "vpandn256->vandnps256"),
                _ => return None,
            };
            if buf[0] == 0xC5 {
                buf[1] &= 0xFC; // pp=00 (NP)
                buf[2] = new_op;
            } else if buf[0] == 0xC4 {
                buf[2] &= 0xFC; // pp=00 (NP)
                buf[3] = new_op;
            } else {
                return None;
            }
            (name, exp_m, false)
        }
        // 9. VBROADCASTSS / VPBROADCASTD xmm, xmm0..7 (5 bytes) -> VPSHUFD xmm, xmm0..7, 0 (5 bytes, AVX1!)
        Mnemonic::Vbroadcastss | Mnemonic::Vpbroadcastd
            if len == 5
                && instr.op0_register().size() == 16
                && instr.op1_kind() == OpKind::Register
                && buf[0] == 0xC4
                && (buf[1] & 0x60) == 0x60 // X=1, B=1 -> src is xmm0..7
                && matches!(buf[3], 0x18 | 0x58) =>
        {
            let r_bit = buf[1] & 0x80;
            let modrm = buf[4];
            buf[0] = 0xC5;
            buf[1] = r_bit | 0x79; // R | vvvv=1111 | L=0 | pp=66
            buf[2] = 0x70; // VPSHUFD
            buf[3] = modrm;
            buf[4] = 0x00; // imm8 = 0 (broadcast lane 0)
            let name = if instr.mnemonic() == Mnemonic::Vbroadcastss {
                "vbroadcastss128[r]->vpshufd"
            } else {
                "vpbroadcastd128[r]->vpshufd"
            };
            (name, Mnemonic::Vpshufd, true)
        }
        _ => return None,
    };

    // Round-trip proof: re-decode at the exact same IP and verify legality & operands.
    let mut dec = Decoder::with_ip(64, &buf[..len], instr.ip(), DecoderOptions::NONE);
    let check = dec.decode();
    if check.is_invalid()
        || check.len() != len
        || check.mnemonic() != expected_mnem
        || classify_instruction(&check).is_some()
    {
        return None;
    }

    if check_imm_zero {
        if check.op_count() != 3
            || check.op0_register() != instr.op0_register()
            || check.op1_register() != instr.op1_register()
            || check.immediate8() != 0
        {
            return None;
        }
    } else {
        if check.op_count() != instr.op_count() {
            return None;
        }
        for i in 0..instr.op_count() {
            if check.op_kind(i) != instr.op_kind(i) {
                return None;
            }
            match instr.op_kind(i) {
                OpKind::Register => {
                    if check.op_register(i) != instr.op_register(i) {
                        return None;
                    }
                }
                OpKind::Memory => {
                    if check.memory_base() != instr.memory_base()
                        || check.memory_index() != instr.memory_index()
                        || check.memory_index_scale() != instr.memory_index_scale()
                        || check.memory_displacement64() != instr.memory_displacement64()
                    {
                        return None;
                    }
                }
                OpKind::Immediate8 => {
                    if check.immediate8() != instr.immediate8() {
                        return None;
                    }
                }
                _ => {}
            }
        }
    }

    Some((rule, buf, len))
}

/// Dry-run simulation on an on-disk PE file: reports exact savings from Layer 1.
pub fn simulate_pe_rewrite(pe: &[u8]) -> anyhow::Result<RewriteStats> {
    let sections = parse_sections(pe)?;
    let mut stats = RewriteStats::default();

    for sec in sections.iter().filter(|s| s.is_executable()) {
        let start = sec.raw_ptr as usize;
        let end = start.saturating_add(sec.raw_size as usize).min(pe.len());
        if start >= end {
            continue;
        }
        let code = &pe[start..end];
        let mut dec =
            Decoder::with_ip(64, code, u64::from(sec.virtual_address), DecoderOptions::NONE);
        while dec.can_decode() {
            let instr = dec.decode();
            if instr.is_invalid() {
                continue;
            }
            let Some(issue) = classify_instruction(&instr) else {
                continue;
            };
            let rel = (instr.ip() - u64::from(sec.virtual_address)) as usize;
            let raw = &code[rel..rel + instr.len()];
            match issue {
                SandyBridgeIssue::SilentWrongResult(_) => {
                    stats.silent_trapped += 1;
                }
                SandyBridgeIssue::IllegalInstruction(_) => {
                    if let Some((rule, _, _)) = try_inplace_avx2_to_avx1(&instr, raw) {
                        stats.in_place_rewritten += 1;
                        *stats.by_rule.entry(rule).or_insert(0) += 1;
                    } else {
                        stats.remaining_veh += 1;
                    }
                }
            }
        }
    }
    Ok(stats)
}

/// Live in-memory patcher for a mapped PE image (called after `LoadLibraryW`,
/// before any title thread executes).
///
/// # Safety
/// `base` must point to a validly mapped PE image whose executable sections are
/// not currently executing on any thread.
#[cfg(windows)]
pub unsafe fn patch_mapped_image(base: usize) -> anyhow::Result<RewriteStats> {
    use core::ffi::c_void;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE_READWRITE, PAGE_PROTECTION_FLAGS, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // Read first 4 KiB page (always mapped on any valid PE), then clamp to SizeOfHeaders.
    let first_page = unsafe { std::slice::from_raw_parts(base as *const u8, 0x1000) };
    let hdr_len = if first_page.get(0..2) == Some(b"MZ") {
        let e_lfanew = u32::from_le_bytes(first_page[0x3C..0x40].try_into().unwrap()) as usize;
        let opt = e_lfanew.saturating_add(24);
        if opt + 64 <= first_page.len() {
            let soh = u32::from_le_bytes(first_page[opt + 60..opt + 64].try_into().unwrap()) as usize;
            soh.clamp(0x400, 0x10000)
        } else {
            0x1000
        }
    } else {
        0x1000
    };
    let header_slice = unsafe { std::slice::from_raw_parts(base as *const u8, hdr_len) };
    let sections = parse_sections(header_slice)?;

    let mut stats = RewriteStats::default();
    let mut new_traps = Vec::new();

    for sec in sections.iter().filter(|s| s.is_executable()) {
        let sec_size = if sec.virtual_size > 0 {
            sec.virtual_size as usize
        } else {
            sec.raw_size as usize
        };
        if sec_size == 0 {
            continue;
        }
        let sec_va = base + sec.virtual_address as usize;
        let mut old_prot: PAGE_PROTECTION_FLAGS = 0;
        let ok = unsafe {
            VirtualProtect(
                sec_va as *const c_void,
                sec_size,
                PAGE_EXECUTE_READWRITE,
                &mut old_prot,
            )
        };
        if ok == 0 {
            anyhow::bail!(
                "VirtualProtect(RWX) failed on section {} at {sec_va:#x}",
                sec.name
            );
        }

        let code_mut = unsafe { std::slice::from_raw_parts_mut(sec_va as *mut u8, sec_size) };
        let mut patches: Vec<(usize, [u8; 15], usize)> = Vec::new();

        {
            let mut dec = Decoder::with_ip(64, code_mut, sec_va as u64, DecoderOptions::NONE);
            while dec.can_decode() {
                let instr = dec.decode();
                if instr.is_invalid() {
                    continue;
                }
                let Some(issue) = classify_instruction(&instr) else {
                    continue;
                };
                let len = instr.len();
                let rel = (instr.ip() - sec_va as u64) as usize;
                let raw = &code_mut[rel..rel + len];

                match issue {
                    SandyBridgeIssue::SilentWrongResult(_) if len >= 2 && len <= 15 => {
                        let mut orig = [0u8; 15];
                        orig[..len].copy_from_slice(raw);
                        new_traps.push(TrapSite {
                            va: instr.ip(),
                            len: len as u8,
                            orig,
                        });
                        let mut ud2 = [0x90u8; 15];
                        ud2[0] = 0x0F;
                        ud2[1] = 0x0B; // UD2
                        patches.push((rel, ud2, len));
                        stats.silent_trapped += 1;
                    }
                    SandyBridgeIssue::IllegalInstruction(_) => {
                        if let Some((rule, rep, rep_len)) = try_inplace_avx2_to_avx1(&instr, raw) {
                            patches.push((rel, rep, rep_len));
                            stats.in_place_rewritten += 1;
                            *stats.by_rule.entry(rule).or_insert(0) += 1;
                        } else {
                            stats.remaining_veh += 1;
                        }
                    }
                    _ => {}
                }
            }
        }

        for (rel, bytes, len) in patches {
            code_mut[rel..rel + len].copy_from_slice(&bytes[..len]);
        }

        let mut dummy: PAGE_PROTECTION_FLAGS = 0;
        let _ = unsafe { VirtualProtect(sec_va as *const c_void, sec_size, old_prot, &mut dummy) };
        let _ = unsafe { FlushInstructionCache(GetCurrentProcess(), sec_va as *const c_void, sec_size) };
    }

    register_traps(new_traps);
    tracing::info!(
        base = format_args!("{base:#x}"),
        in_place = stats.in_place_rewritten,
        silent_trapped = stats.silent_trapped,
        remaining_veh = stats.remaining_veh,
        "kapemero-isa: Sandy Bridge static pass applied"
    );
    Ok(stats)
}